//! `ext.call`: ask a service outside the runtime to do something (the v1
//! "Bonus"). This file only sends one HTTP request and says what the answer
//! means. The rules around it (policy, intent, retries after a crash) are in
//! `gateway.rs` and `recovery.rs`.
//!
//! The one thing that matters here is being honest about what an answer
//! proves (D-077):
//!
//! | What came back | Meaning |
//! |---|---|
//! | HTTP 2xx | the service did it (now, or earlier under the same key) |
//! | HTTP 4xx | the service refused; it did nothing |
//! | anything else: a timeout, a dropped connection, HTTP 5xx, a redirect | **unknown**: it may or may not have been done |
//!
//! "Unknown" is never turned into "failed". A request that timed out may
//! still have been carried out.

use std::time::Duration;

/// What one request, or a series of them with the same key, established.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Applied { status: u16, body: String },
    Refused { status: u16, body: String },
    Unknown { why: String },
}

/// The idempotency key of one tool call: the execution id and the call id.
///
/// It is worked out from things that are already in the log, not drawn at
/// random, so the runtime that sends the request and a later recovery that
/// sends it again cannot disagree about it. Execution ids are unique per
/// state folder and call ids are never reused inside an execution, so one
/// key means one intended effect (D-077).
///
/// The prefix stays `agentos-` after the rename to norn (D-134): an
/// execution left uncertain by an older version is reconciled by sending its
/// call again, and a different key would make the service apply it twice.
pub fn idempotency_key(execution_id: &str, call_id: u64) -> String {
    format!("agentos-{execution_id}-c{call_id}")
}

/// Where and how one request is sent. `headers` hold real secret values
/// (M21): a `Target` is built just before sending and never stored.
#[derive(Clone)]
pub struct Target {
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// PEM of the one certificate authority to trust (`ca_file`, D-157);
    /// `None`: the compiled-in list.
    pub ca_pem: Option<Vec<u8>>,
    /// The policy's secrets, to take out of the answer before it is cut to
    /// size (B-023): a secret cut in half would no longer be recognised.
    pub secrets: crate::secrets::Secrets,
}

impl Target {
    pub fn plain(url: &str) -> Target {
        Target { url: url.to_string(), headers: Vec::new(), ca_pem: None, secrets: Default::default() }
    }

    /// The target for `url`, with the header templates filled in from
    /// `secrets` and the CA file read.
    pub fn build(url: &str, headers: &std::collections::BTreeMap<String, String>, ca_file: Option<&str>, secrets: &crate::secrets::Secrets) -> anyhow::Result<Target> {
        use anyhow::Context;
        let headers = headers.iter().map(|(k, v)| Ok((k.clone(), secrets.expand(v)?))).collect::<anyhow::Result<Vec<_>>>()?;
        let ca_pem = match ca_file {
            Some(f) => Some(std::fs::read(f).with_context(|| format!("reading ca_file {f}"))?),
            None => None,
        };
        Ok(Target { url: url.to_string(), headers, ca_pem, secrets: secrets.clone() })
    }
}

/// Send `payload` to the target once, with `key` as the `Idempotency-Key` header.
pub fn send(target: &Target, key: &str, payload: &str, timeout: Duration, max_body: usize) -> Answer {
    let mut tls = ureq::tls::TlsConfig::builder();
    if let Some(pem) = &target.ca_pem {
        // Trust this authority only, for this service (D-157, E5).
        match ureq::tls::Certificate::from_pem(pem) {
            Ok(cert) => tls = tls.root_certs(ureq::tls::RootCerts::new_with_certs(&[cert])),
            Err(e) => return Answer::Unknown { why: format!("ca_file is not a PEM certificate: {e}") },
        }
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls.build())
        .timeout_global(Some(timeout))
        // A status code is an answer to classify, not an error.
        .http_status_as_error(false)
        // The policy only allows 127.0.0.1 (D-074). A redirect could point
        // anywhere, so none is followed: it comes back as an error, which
        // counts as "unknown". The same goes for a proxy named in the
        // environment (`http_proxy`), which ureq would otherwise use.
        .max_redirects(0)
        .proxy(None)
        .build()
        .into();
    let mut req = agent.post(&target.url).header("Idempotency-Key", key).header("Content-Type", "text/plain; charset=utf-8");
    for (k, v) in &target.headers {
        req = req.header(k, v);
    }
    let sent = req.send(payload);
    let mut resp = match sent {
        Ok(resp) => resp,
        Err(e) => return Answer::Unknown { why: e.to_string() },
    };
    let status = resp.status().as_u16();
    let body = read_body(&mut resp.body_mut().as_reader(), max_body, &target.secrets);
    match status {
        200..=299 => Answer::Applied { status, body },
        400..=499 => Answer::Refused { status, body },
        other => Answer::Unknown { why: format!("the service answered HTTP {other}") },
    }
}

/// At most `max_body` bytes of the answer's body, as text (B-022).
///
/// Before, the body was read with ureq's `read_to_string`, which gives up on
/// a body over 10 MiB or one that is not UTF-8; the error was dropped and
/// the agent was told "HTTP 200, body empty", which is false. Now only what
/// is kept is read (plus a little, below), bytes that are not UTF-8 become
/// U+FFFD, and if the connection breaks halfway, what came is kept. The
/// status line already says what happened, so the answer stands either way.
///
/// Secrets are taken out before the cut, not after (B-023): a secret that
/// straddles the cut would leave its first part behind, and `redact` only
/// knows whole values. So the read goes on for the longest secret's length
/// (and 3 bytes, for a character cut in half) past `max_body`; whatever lies
/// in that margin is redacted whole and then cut away.
///
/// That is not enough when the read itself stops early (B-027): at the end
/// of the window, or where the connection broke, the last bytes can be the
/// first part of a secret, and whole copies before it shrink when they are
/// redacted, which pulls that part inside `max_body`. So when the answer did
/// not end cleanly, any first part of a secret at the end of what was read
/// is dropped before redacting.
pub fn read_body(r: &mut impl std::io::Read, max_body: usize, secrets: &crate::secrets::Secrets) -> String {
    use std::io::Read;
    let window = max_body + secrets.longest() + 3;
    let mut bytes = Vec::new();
    // `read_to_end` keeps what it read before an error (std's contract).
    // One byte past the window tells "the answer ended here" from "cut here".
    let read = r.take(window as u64 + 1).read_to_end(&mut bytes);
    let ended = read.is_ok() && bytes.len() <= window;
    bytes.truncate(window);
    if !ended {
        secrets.drop_partial_at_end(&mut bytes);
    }
    let mut body = secrets.redact(&String::from_utf8_lossy(&bytes));
    if body.len() > max_body {
        let mut cut = max_body;
        while !body.is_char_boundary(cut) {
            cut -= 1;
        }
        body.truncate(cut);
    }
    body
}

/// Send until there is a definite answer, at most `attempts` times, always
/// with the same key. Returns the answer and how many requests were sent.
///
/// Sending again is safe only because the key is the same: the service
/// promises to apply a key at most once and to repeat its first answer.
pub fn send_until_answered(target: &Target, key: &str, payload: &str, timeout: Duration, attempts: u32, max_body: usize) -> (Answer, u32) {
    let mut last = Answer::Unknown { why: "no request was sent".into() };
    for n in 1..=attempts.max(1) {
        last = send(target, key, payload, timeout, max_body);
        if !matches!(last, Answer::Unknown { .. }) {
            return (last, n);
        }
    }
    (last, attempts.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::Secrets;

    /// B-023: a secret that straddles the limit is redacted whole first, so
    /// no part of its value is kept.
    #[test]
    fn a_secret_across_the_limit_leaves_no_part_behind() {
        let s = Secrets::for_test(&[("TOKEN", "tok-1234567890")]);
        let text = "0123456789tok-1234567890 and more";
        for max in 0..text.len() + 2 {
            let body = read_body(&mut text.as_bytes(), max, &s);
            assert!(body.len() <= max);
            assert!(!body.contains("tok-"), "max {max}: {body}");
        }
        assert_eq!(read_body(&mut text.as_bytes(), 1000, &s), "0123456789[secret:TOKEN] and more");
    }

    /// B-027: whole copies before the cut shrink when they are redacted, so
    /// the cut moves past the end of what was read. A copy that the read
    /// window cut in half must not survive there.
    #[test]
    fn a_secret_cut_by_the_read_window_leaves_no_part_behind() {
        let token = "tok-0123456789abcdefghijklmnopqrstuvwxyz";
        let s = Secrets::for_test(&[("TOKEN", token)]);
        let text = format!("{token}{token}{token}xxxx{token} end");
        for max in 0..text.len() + 2 {
            let body = read_body(&mut text.as_bytes(), max, &s);
            assert!(body.len() <= max);
            assert!(!body.contains("tok-"), "max {max}: {body}");
        }
    }

    /// B-027: a connection that breaks in the middle of a secret leaves
    /// its first part at the end of what came; that part goes too.
    #[test]
    fn a_secret_cut_by_a_broken_connection_leaves_no_part_behind() {
        struct Broken<'a>(&'a [u8]);
        impl std::io::Read for Broken<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.0.is_empty() {
                    return Err(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "reset"));
                }
                let n = buf.len().min(self.0.len());
                buf[..n].copy_from_slice(&self.0[..n]);
                self.0 = &self.0[n..];
                Ok(n)
            }
        }
        let s = Secrets::for_test(&[("TOKEN", "tok-1234567890")]);
        let body = read_body(&mut Broken(b"answer: tok-12345"), 1000, &s);
        assert_eq!(body, "answer: ");
        // A whole answer that merely ends like a secret begins is kept.
        assert_eq!(read_body(&mut "the end: t".as_bytes(), 1000, &s), "the end: t");
    }

    #[test]
    fn a_character_is_never_cut_in_half() {
        let body = read_body(&mut "aé".as_bytes(), 2, &Secrets::default());
        assert_eq!(body, "a");
    }
}
