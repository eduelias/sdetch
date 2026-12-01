//! cloud-init `nocloud` files for the boot partition, as Raspberry Pi Imager writes them.
//! They are JSON, which every YAML parser reads, so no value needs hand-made quoting.

use crate::bootfs::Op;
use crate::error::{Error, Result};
use crate::profile::Profile;
use sdetch_core::bootpath::BootPath;
use serde_json::{Map, Value, json};

fn path(name: &str) -> Result<BootPath> {
    BootPath::parse(name).map_err(|e| Error::Preset(format!("{name}: {e:?}")))
}

fn put(name: &str, text: String) -> Result<Op> {
    Ok(Op::Put {
        path: path(name)?,
        data: text.into_bytes(),
    })
}

fn user_data(p: &Profile) -> Result<Value> {
    let mut m = Map::new();
    if let Some(h) = &p.hostname {
        m.insert("hostname".into(), json!(h));
        m.insert("manage_etc_hosts".into(), json!(true));
    }
    if let Some(t) = &p.timezone {
        m.insert("timezone".into(), json!(t));
    }
    let keys = p
        .ssh
        .as_ref()
        .map(|s| s.authorized_keys.clone())
        .unwrap_or_default();
    match &p.user {
        Some(u) => {
            let hash = p.password_hash()?;
            let mut user = Map::new();
            user.insert("name".into(), json!(u.name));
            user.insert("shell".into(), json!("/bin/bash"));
            user.insert("lock_passwd".into(), json!(hash.is_none()));
            if let Some(h) = hash {
                user.insert("passwd".into(), json!(h));
            }
            if !keys.is_empty() {
                user.insert("ssh_authorized_keys".into(), json!(keys));
            }
            user.insert("sudo".into(), json!("ALL=(ALL) NOPASSWD:ALL"));
            if !u.groups.is_empty() {
                user.insert("groups".into(), json!(u.groups.join(",")));
            }
            m.insert("user".into(), Value::Object(user));
        }
        None if !keys.is_empty() => return Err(Error::Preset("keys need a user".into())),
        None => {}
    }
    if let Some(s) = &p.ssh {
        m.insert("ssh_pwauth".into(), json!(s.password_authentication));
        if s.enable {
            m.insert(
                "runcmd".into(),
                json!([[
                    "sh",
                    "-c",
                    "systemctl enable --now ssh || systemctl enable --now sshd"
                ]]),
            );
        }
    }
    if let Some(px) = &p.proxy {
        let mut content = String::new();
        for (name, v) in [
            ("http_proxy", &px.http),
            ("https_proxy", &px.https),
            ("no_proxy", &px.no_proxy),
        ] {
            if let Some(v) = v {
                for n in [name.to_owned(), name.to_uppercase()] {
                    content += &format!("export {n}='{v}'\n");
                }
            }
        }
        if !content.is_empty() {
            m.insert(
                "write_files".into(),
                json!([{"path": "/etc/profile.d/90-sdetch-proxy.sh", "permissions": "0644", "content": content}]),
            );
        }
        let mut apt = Map::new();
        if let Some(h) = &px.http {
            apt.insert("http_proxy".into(), json!(h));
        }
        if let Some(h) = &px.https {
            apt.insert("https_proxy".into(), json!(h));
        }
        if !apt.is_empty() {
            m.insert("apt".into(), Value::Object(apt));
        }
    }
    Ok(Value::Object(m))
}

fn network_config(p: &Profile) -> Option<Value> {
    let w = p.wifi.as_ref()?;
    let interface = w.interface.as_deref().unwrap_or("wlan0");
    let mut ap = match &w.psk {
        Some(psk) => json!({"password": psk}),
        None => json!({"auth": {"key-management": "none"}}),
    };
    if w.hidden {
        ap["hidden"] = json!(true);
    }
    let mut iface = json!({
        "dhcp4": true,
        "optional": true,
        "access-points": {w.ssid.as_str(): ap},
    });
    if let Some(c) = &w.country {
        iface["regulatory-domain"] = json!(c);
    }
    Some(json!({"network": {"version": 2, "wifis": {interface: iface}}}))
}

/// The files for `p`; with `has_cmdline`, also the `cmdline.txt` edit that selects them.
pub fn ops(p: &Profile, instance_id: &str, has_cmdline: bool) -> Result<Vec<Op>> {
    let mut ops = vec![
        put("user-data", format!("#cloud-config\n{}\n", user_data(p)?))?,
        put("meta-data", format!("instance-id: {instance_id}\n"))?,
    ];
    if let Some(n) = network_config(p) {
        ops.push(put("network-config", format!("{n}\n"))?);
    }
    if has_cmdline {
        ops.push(Op::AppendToFirstLine {
            path: path("cmdline.txt")?,
            text: format!(" ds=nocloud;i={instance_id}"),
            unless: "ds=nocloud".into(),
        });
    }
    Ok(ops)
}
