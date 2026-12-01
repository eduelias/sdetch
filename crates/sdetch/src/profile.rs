//! One TOML file describing a machine: Wi-Fi, proxy, SSH keys, user, hostname. Nothing in
//! here prints a value: errors name the key, and `Debug` hides the secrets.

use crate::error::{Error, Result};
use serde::Deserialize;
use sha_crypt::{PasswordHasher, ShaCrypt};
use std::fmt;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub hostname: Option<String>,
    pub timezone: Option<String>,
    pub user: Option<User>,
    pub ssh: Option<Ssh>,
    pub wifi: Option<Wifi>,
    pub proxy: Option<Proxy>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct User {
    pub name: String,
    pub password: Option<String>,
    pub password_hash: Option<String>,
    #[serde(default)]
    pub groups: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ssh {
    #[serde(default)]
    pub enable: bool,
    #[serde(default)]
    pub password_authentication: bool,
    #[serde(default)]
    pub authorized_keys: Vec<String>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wifi {
    pub ssid: String,
    pub psk: Option<String>,
    #[serde(default)]
    pub hidden: bool,
    pub country: Option<String>,
    /// cloud-init uses "wlan0" when `None`.
    pub interface: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proxy {
    pub http: Option<String>,
    pub https: Option<String>,
    pub no_proxy: Option<String>,
}

fn stars<T>(v: &Option<T>) -> &'static str {
    if v.is_some() { "Some(***)" } else { "None" }
}

impl fmt::Debug for User {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("User")
            .field("name", &self.name)
            .field("password", &format_args!("{}", stars(&self.password)))
            .field(
                "password_hash",
                &format_args!("{}", stars(&self.password_hash)),
            )
            .field("groups", &self.groups)
            .finish()
    }
}

impl fmt::Debug for Wifi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Wifi")
            .field("ssid", &self.ssid)
            .field("psk", &format_args!("{}", stars(&self.psk)))
            .field("hidden", &self.hidden)
            .field("country", &self.country)
            .field("interface", &self.interface)
            .finish()
    }
}

fn bad<T>(msg: &str) -> Result<T> {
    Err(Error::Profile(msg.to_owned()))
}

/// `[a-z_][a-z0-9_-]{0,31}`
fn name_ok(s: &str) -> bool {
    let mut chars = s.chars();
    s.len() <= 32
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

fn hostname_ok(s: &str) -> bool {
    (1..=63).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

fn printable(s: &str) -> bool {
    s.bytes().all(|b| (0x20..=0x7e).contains(&b))
}

fn psk_ok(s: &str) -> bool {
    ((8..=63).contains(&s.len()) && printable(s))
        || (s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn proxy_ok(s: &str) -> bool {
    s.bytes()
        .all(|b| (0x21..=0x7e).contains(&b) && !matches!(b, b'\'' | b'"' | b'\\' | b'$' | b'`'))
}

/// Error text that never echoes a value: `toml` repeats the offending text in some messages.
fn clean(e: &toml::de::Error, text: &str) -> String {
    let line = e
        .span()
        .map(|s| text.get(..s.start).unwrap_or("").matches('\n').count() + 1);
    let msg = e.message();
    let msg = if msg.starts_with("unknown field")
        || msg.starts_with("missing field")
        || msg.starts_with("duplicate")
    {
        msg
    } else {
        "wrong type or value, or not valid TOML"
    };
    match line {
        Some(n) => format!("line {n}: {msg}"),
        None => msg.to_owned(),
    }
}

impl Profile {
    /// Parse and validate.
    pub fn parse(text: &str) -> Result<Profile> {
        let p: Profile = toml::from_str(text).map_err(|e| Error::Profile(clean(&e, text)))?;
        p.validate()?;
        Ok(p)
    }

    fn validate(&self) -> Result<()> {
        if self.hostname.as_deref().is_some_and(|h| !hostname_ok(h)) {
            return bad("hostname: 1 to 63 of a-z, 0-9 and -, not starting or ending with -");
        }
        if self.timezone.as_deref().is_some_and(|t| {
            !(1..=64).contains(&t.len())
                || !t
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '+'))
        }) {
            return bad("timezone: 1 to 64 of letters, digits, / _ - +");
        }
        if let Some(u) = &self.user {
            if !name_ok(&u.name) {
                return bad("user.name: [a-z_][a-z0-9_-]{0,31}");
            }
            if u.password.is_some() && u.password_hash.is_some() {
                return bad("user: give password or password_hash, not both");
            }
            if u.password_hash.as_deref().is_some_and(|h| {
                !h.starts_with('$') || h.chars().any(|c| c.is_whitespace() || c == ':')
            }) {
                return bad("user.password_hash: must start with $ and hold no whitespace or :");
            }
            if u.groups.iter().any(|g| !name_ok(g)) {
                return bad("user.groups: each like user.name");
            }
        }
        if let Some(s) = &self.ssh {
            if s.authorized_keys.iter().any(|k| {
                k.contains(['\n', '\r'])
                    || !["ssh-", "ecdsa-", "sk-"].iter().any(|p| k.starts_with(p))
            }) {
                return bad(
                    "ssh.authorized_keys: one line each, starting with ssh-, ecdsa- or sk-",
                );
            }
        }
        if let Some(w) = &self.wifi {
            if !(1..=32).contains(&w.ssid.len()) || w.ssid.chars().any(char::is_control) {
                return bad("wifi.ssid: 1 to 32 bytes, no control characters");
            }
            if w.psk.as_deref().is_some_and(|p| !psk_ok(p)) {
                return bad("wifi.psk: 8 to 63 printable ASCII characters, or 64 hex digits");
            }
            if w.country
                .as_deref()
                .is_some_and(|c| c.len() != 2 || !c.bytes().all(|b| b.is_ascii_uppercase()))
            {
                return bad("wifi.country: two uppercase letters");
            }
            if w.interface.as_deref().is_some_and(|i| {
                !(1..=15).contains(&i.len())
                    || !i
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            }) {
                return bad("wifi.interface: 1 to 15 of letters, digits, - _");
            }
        }
        if let Some(p) = &self.proxy {
            for (key, v) in [("http", &p.http), ("https", &p.https)] {
                if v.as_deref()
                    .is_some_and(|v| !(v.starts_with("http://") || v.starts_with("https://")))
                {
                    return Err(Error::Profile(format!(
                        "proxy.{key}: must start with http:// or https://"
                    )));
                }
            }
            for (key, v) in [
                ("http", &p.http),
                ("https", &p.https),
                ("no_proxy", &p.no_proxy),
            ] {
                if v.as_deref().is_some_and(|v| !proxy_ok(v)) {
                    return Err(Error::Profile(format!(
                        "proxy.{key}: printable ASCII without space, quotes, backslash, $ or backtick"
                    )));
                }
            }
        }
        Ok(())
    }

    /// The given hash, or the SHA-512 crypt (`$6$`) of `password`, with default rounds.
    pub fn password_hash(&self) -> Result<Option<String>> {
        let Some(u) = &self.user else { return Ok(None) };
        if let Some(h) = &u.password_hash {
            return Ok(Some(h.clone()));
        }
        let Some(pw) = &u.password else {
            return Ok(None);
        };
        ShaCrypt::default()
            .hash_password(pw.as_bytes())
            .map(|h| Some(h.as_str().to_owned()))
            .map_err(|_| Error::Profile("user.password: could not be hashed".into()))
    }
}
