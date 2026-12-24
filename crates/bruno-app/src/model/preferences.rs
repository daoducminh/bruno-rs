//! What people choose for the whole app, and the folder where it is kept.

use std::path::{Path, PathBuf};

use bruno_engine::network::{system_proxies, Trust};
use bruno_engine::runner::{Mode, Options};
use bruno_lang::js;
use serde_json::{json, Value};

use super::json::{is_set, text};
use super::snippet::Target;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Look {
    #[default]
    System,
    Light,
    Dark,
}

/// Which proxy requests take when their collection has none of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ProxyMode {
    #[default]
    System,
    Off,
    Own,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Preferences {
    pub look: Look,
    pub code_size: f32,
    /// The answer stands under the request, not next to it.
    pub is_stacked: bool,
    /// Requests and settings are saved a moment after they change.
    pub saves_itself: bool,
    pub checks_certificates: bool,
    /// The file with authorities to trust, if any.
    pub authorities: String,
    pub keeps_system_authorities: bool,
    /// In milliseconds. None at all when it is 0.
    pub timeout: u64,
    pub sends_cookies: bool,
    pub keeps_cookies: bool,
    pub proxy: ProxyMode,
    /// The settings of the own proxy, in the form that collections use.
    pub own_proxy: Value,
    /// The language that requests become code in.
    pub code: Target,
}

impl Default for Preferences {
    fn default() -> Self {
        Preferences {
            look: Look::System,
            code_size: 13.0,
            is_stacked: false,
            saves_itself: false,
            checks_certificates: true,
            authorities: String::new(),
            keeps_system_authorities: true,
            timeout: 0,
            sends_cookies: true,
            keeps_cookies: true,
            proxy: ProxyMode::System,
            own_proxy: empty_proxy(),
            code: Target::Curl,
        }
    }
}

/// The settings of a proxy that nobody has filled in.
pub fn empty_proxy() -> Value {
    json!({
        "protocol": "http", "hostname": "", "port": null,
        "auth": {"disabled": true, "username": "", "password": ""},
        "bypassProxy": "",
    })
}

impl Preferences {
    pub fn from_json(value: &Value) -> Self {
        let standard = Preferences::default();
        let flag = |name: &str, other: bool| value.get(name).and_then(Value::as_bool).unwrap_or(other);
        Preferences {
            look: match text(value, "look") {
                "light" => Look::Light,
                "dark" => Look::Dark,
                _ => Look::System,
            },
            code_size: value.get("codeSize").and_then(Value::as_f64).map_or(13.0, |size| size.clamp(9.0, 28.0) as f32),
            is_stacked: flag("stacked", standard.is_stacked),
            saves_itself: flag("autosave", standard.saves_itself),
            checks_certificates: flag("checkCertificates", standard.checks_certificates),
            authorities: text(value, "authorities").into(),
            keeps_system_authorities: flag("systemAuthorities", standard.keeps_system_authorities),
            timeout: value.get("timeout").and_then(Value::as_u64).unwrap_or(standard.timeout),
            sends_cookies: flag("sendCookies", standard.sends_cookies),
            keeps_cookies: flag("keepCookies", standard.keeps_cookies),
            proxy: match text(value, "proxy") {
                "off" => ProxyMode::Off,
                "own" => ProxyMode::Own,
                _ => ProxyMode::System,
            },
            own_proxy: value.get("ownProxy").filter(|v| v.is_object()).cloned().unwrap_or(standard.own_proxy),
            code: Target::named(text(value, "code")),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "look": match self.look { Look::System => "system", Look::Light => "light", Look::Dark => "dark" },
            "codeSize": self.code_size,
            "stacked": self.is_stacked,
            "autosave": self.saves_itself,
            "checkCertificates": self.checks_certificates,
            "authorities": self.authorities,
            "systemAuthorities": self.keeps_system_authorities,
            "timeout": self.timeout,
            "sendCookies": self.sends_cookies,
            "keepCookies": self.keeps_cookies,
            "proxy": match self.proxy { ProxyMode::System => "system", ProxyMode::Off => "off", ProxyMode::Own => "own" },
            "ownProxy": self.own_proxy,
            "code": self.code.id(),
        })
    }

    /// The same for the engine.
    pub fn options(&self, mode: Mode) -> Options {
        let file = Some(PathBuf::from(&self.authorities)).filter(|file| !file.as_os_str().is_empty());
        let own = json!({"inherit": false, "config": self.own_proxy});
        Options {
            mode,
            insecure: !self.checks_certificates,
            trust: match file {
                Some(file) if !self.keeps_system_authorities => Trust::File(file),
                file => Trust::System(file),
            },
            send_no_cookies: !self.sends_cookies,
            store_no_cookies: !self.keeps_cookies,
            no_proxy: false,
            system_proxy: system_proxies().filter(|_| self.proxy == ProxyMode::System),
            proxy: (self.proxy == ProxyMode::Own && !text(&self.own_proxy, "hostname").is_empty()).then_some(own),
            certificates: Vec::new(),
            timeout: (self.timeout > 0).then_some(self.timeout as f64),
            agent: Some(concat!("bruno-rs/", env!("CARGO_PKG_VERSION")).into()),
            safe: true,
        }
    }
}

/// The folder with everything that the app remembers.
#[derive(Clone, Debug)]
pub struct Store {
    pub folder: PathBuf,
}

impl Store {
    /// The place where programs keep their settings on this system.
    pub fn standard() -> Option<Self> {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
        let folder = if cfg!(windows) {
            var("APPDATA")
        } else if cfg!(target_os = "macos") {
            var("HOME").map(|home| home.join("Library/Application Support"))
        } else {
            var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config")))
        };
        Some(Store { folder: folder?.join("bruno-rs") })
    }

    pub fn read(&self, name: &str) -> Option<Value> {
        serde_json::from_str(&std::fs::read_to_string(self.folder.join(name)).ok()?).ok()
    }

    /// Replaces a file in one step, so that it is never half written. Nobody else may read it.
    pub fn write(&self, name: &str, value: &Value) -> Result<(), String> {
        let file = self.folder.join(name);
        let (text, new) = (js::json_stringify(value, 2) + "\n", self.folder.join(format!("{name}.new")));
        let write = || {
            std::fs::create_dir_all(&self.folder)?;
            write_private(&new, text.as_bytes())?;
            std::fs::rename(&new, &file)
        };
        write().map_err(|e: std::io::Error| format!("Cannot write {}: {e}", file.display()))
    }
}

#[cfg(unix)]
fn write_private(path: &Path, content: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    // An old file would keep its mode.
    let _ = std::fs::remove_file(path);
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?.write_all(content)
}

#[cfg(not(unix))]
fn write_private(path: &Path, content: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, content)
}

/// Whether the settings of a proxy ask for a login.
pub fn proxy_has_login(proxy: &Value) -> bool {
    !is_set(proxy, "auth.disabled")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_survive_the_disk() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store { folder: folder.path().join("a/b") };
        assert_eq!(store.read("settings.json"), None);
        let mut preferences = Preferences { look: Look::Dark, timeout: 1500, saves_itself: true, ..Default::default() };
        preferences.proxy = ProxyMode::Own;
        preferences.own_proxy["hostname"] = "proxy.test".into();
        store.write("settings.json", &preferences.to_json()).unwrap();
        store.write("settings.json", &preferences.to_json()).unwrap();
        assert_eq!(Preferences::from_json(&store.read("settings.json").unwrap()), preferences);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(store.folder.join("settings.json")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn wrong_preferences_are_the_standard_ones() {
        let value = json!({"look": 7, "codeSize": "big", "timeout": -1, "ownProxy": []});
        assert_eq!(Preferences::from_json(&value), Preferences::default());
    }

    #[test]
    fn preferences_reach_the_engine() {
        let mut preferences = Preferences { checks_certificates: false, timeout: 20, ..Default::default() };
        preferences.authorities = "/ca.pem".into();
        preferences.keeps_system_authorities = false;
        let options = preferences.options(Mode::Standalone);
        assert!(options.insecure && options.safe);
        assert_eq!((options.timeout, options.trust), (Some(20.0), Trust::File("/ca.pem".into())));
        assert!(options.proxy.is_none());
        preferences.proxy = ProxyMode::Own;
        assert!(preferences.options(Mode::Standalone).proxy.is_none(), "it has no host");
        preferences.own_proxy["hostname"] = "proxy.test".into();
        assert!(preferences.options(Mode::Standalone).proxy.is_some());
    }
}
