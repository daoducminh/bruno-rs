//! Which way a request takes: its proxy, its client certificate and whom it trusts.

use std::path::PathBuf;
use std::sync::Arc;

use url::Url;

use crate::files;
use crate::http::{default_port, Error};
use crate::identity::{Identity, Setting, Unread};
use crate::style;
use crate::watch::{Purpose, Watch};

#[derive(Clone, Default, Debug)]
pub struct Proxy {
    /// Empty when the settings name no protocol or no host.
    pub uri: String,
    /// Hosts that are reached directly.
    pub bypass: String,
    /// `user:password`, if they are not in the address.
    pub login: Option<String>,
}

/// The proxies of the environment: for http, for https, and the hosts that are reached directly.
pub type SystemProxies = (Option<String>, Option<String>, String);

/// The proxies in the variables of the environment; lowercase names win.
pub fn system_proxies() -> Option<SystemProxies> {
    let var = |name: &str| {
        [name.to_string(), name.to_uppercase()].iter().find_map(|n| std::env::var(n).ok().filter(|v| !v.is_empty()))
    };
    let proxy = |name: &str| {
        let uri = var(name).or_else(|| var("all_proxy"))?;
        Some(if uri.contains("://") { uri } else { format!("http://{uri}") })
    };
    let (http, https) = (proxy("http_proxy"), proxy("https_proxy"));
    (http.is_some() || https.is_some()).then(|| (http, https, var("no_proxy").unwrap_or_default()))
}

/// Whose word counts for the certificate of a server. `NODE_EXTRA_CA_CERTS` always adds to it.
#[derive(Clone, Default, Debug, PartialEq)]
pub enum Trust {
    /// The authorities that come with Node.js.
    #[default]
    Bundled,
    /// Also those of the system, and those in a file.
    System(Option<PathBuf>),
    /// Only those in a file.
    File(PathBuf),
}

impl Trust {
    pub fn file(&self) -> Option<&PathBuf> {
        match self {
            Trust::Bundled => None,
            Trust::System(file) => file.as_ref(),
            Trust::File(file) => Some(file),
        }
    }

    fn check(&self, watch: &Watch) -> Result<(), Error> {
        let Some(file) = self.file() else { return Ok(()) };
        files::read(file).map(drop).map_err(|e| {
            let message = format!("Unable to load custom CA certificate: {e}");
            watch.warn(&format!("Failed to read custom CA certificate from {}: {e}", file.display()));
            watch.warn(&format!("Error configuring CA certificates: {message}"));
            Error::new(message)
        })
    }
}

/// What a collection and the command line say about connections.
#[derive(Clone, Default, Debug)]
pub struct Network {
    pub insecure: bool,
    pub trust: Trust,
    pub certificates: Vec<Setting>,
    /// Where the paths of the certificates begin.
    pub folder: PathBuf,
    pub proxy: Option<Proxy>,
    pub system: Option<SystemProxies>,
    pub watch: Watch,
}

/// How the connections of one request are made. The default is what Node.js does by itself.
#[derive(Clone, Default, Debug)]
pub struct Transport {
    pub insecure: bool,
    pub trust: Trust,
    pub identity: Option<Arc<Identity>>,
    pub proxy: Option<Proxy>,
    pub system: Option<SystemProxies>,
    /// The protocol it is for, if it is not for both.
    pub only: Option<&'static str>,
    pub watch: Watch,
}

/// Why a request cannot begin.
pub enum Unusable {
    /// The address of the proxy is not a URL.
    Address(String),
    Because(Error),
}

impl From<Error> for Unusable {
    fn from(e: Error) -> Self {
        Unusable::Because(e)
    }
}

impl std::fmt::Display for Unusable {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Unusable::Address(_) => f.write_str("Invalid URL"),
            Unusable::Because(e) => f.write_str(&e.message),
        }
    }
}

/// The `no_proxy` rules of the `proxy-from-env` package.
fn should_use_proxy(url: &Url, bypass: &str) -> bool {
    if bypass == "*" {
        return false;
    }
    let host = url.host_str().unwrap_or_default();
    let port = url.port().unwrap_or(default_port(url.scheme()));
    bypass.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).filter(|s| !s.is_empty()).all(|rule| {
        let (name, rule_port) = match rule.rsplit_once(':') {
            Some((n, p)) if !n.is_empty() && !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
                (n, p.parse().unwrap_or(0))
            }
            _ => (rule, 0),
        };
        if rule_port != 0 && rule_port != port {
            return true;
        }
        if !name.starts_with(['.', '*']) {
            return host != name;
        }
        !host.ends_with(name.strip_prefix('*').unwrap_or(name))
    })
}

impl Network {
    fn identity(&self, url: &str, by_script: bool) -> (Option<Arc<Identity>>, Option<Unread>) {
        let Some(setting) = self.certificates.iter().find(|c| c.is_for(url, by_script)) else { return (None, None) };
        let (identity, unread) = setting.read(&self.folder, by_script);
        (Some(Arc::new(identity)), unread)
    }

    /// For a request of the collection that begins at `url`. Redirects keep its client certificate
    /// but look for their own proxy.
    pub fn for_request(&self, url: &str) -> Result<Transport, Error> {
        if !self.insecure {
            self.trust.check(&self.watch)?;
        }
        let (identity, unread) = self.identity(url, false);
        if let Some(Unread { files, error }) = unread {
            match self.watch.is_on() {
                true => self.watch.warn(&format!("Error reading {files} file {}", error.message)),
                false => {
                    println!("{} {}", style::red(format!("Error reading {files} file")), style::red(error.message))
                }
            }
        }
        let target = Url::parse(url).map_err(|_| Error::new("Invalid URL"))?;
        // Only here does the original go on without a proxy whose address it cannot read.
        let usable = |uri: &Option<String>| uri.clone().filter(|uri| Url::parse(uri).is_ok());
        let transport = Transport {
            insecure: self.insecure,
            trust: self.trust.clone(),
            identity,
            proxy: self.proxy.clone(),
            system: self.system.as_ref().map(|(http, https, none)| (usable(http), usable(https), none.clone())),
            only: None,
            watch: self.watch.call(Purpose::Request),
        };
        if target.scheme() == "https" && !self.insecure {
            transport.check_identity()?;
        }
        match transport.proxy_for(&target).map(|uri| Url::parse(&uri)) {
            Some(Err(_)) => Err(Error::new("Invalid URL")),
            _ => Ok(transport),
        }
    }

    /// For `bru.sendRequest` and token requests, which `purpose` tells, by the address as it was given. They choose their
    /// way once, and for one protocol. Requests that a redirect sends to the other one leave it:
    /// see `Transport::is_for`.
    pub fn for_script(&self, url: &str, purpose: Purpose) -> Result<Transport, Unusable> {
        if !self.insecure {
            self.trust.check(&self.watch)?;
        }
        let (identity, unread) = self.identity(url, true);
        if let Some(Unread { files, error }) = unread {
            self.watch.warn(&format!("Error reading {files} file {}", error.show(self.watch.errors())));
            return Err(Error::new(format!("Error reading {files} file: {error}")).into());
        }
        let protocol = if url.is_empty() || url.starts_with("https:") { "https" } else { "http" };
        let target = Url::parse(url).ok().filter(Url::has_host);
        let is_proxied = |bypass: &str| match &target {
            Some(target) => should_use_proxy(target, bypass),
            None => bypass.trim().is_empty(),
        };
        let uri = match (&self.proxy, &self.system) {
            (Some(proxy), _) if is_proxied(&proxy.bypass) => Some(proxy.uri.clone()),
            (None, Some((http, https, none))) if is_proxied(none) => {
                if protocol == "https" {
                    https.clone()
                } else {
                    http.clone()
                }
            }
            _ => None,
        };
        if uri.as_ref().is_some_and(String::is_empty) {
            return Err(Error::new("Proxy protocol and hostname are required when proxy is enabled").into());
        }
        let transport = Transport {
            insecure: self.insecure,
            trust: self.trust.clone(),
            identity,
            proxy: uri.clone().map(|uri| Proxy { uri, ..Proxy::default() }),
            system: None,
            only: Some(protocol),
            watch: self.watch.call(purpose),
        };
        let proxy = uri.as_deref().map(Url::parse);
        let is_secure = protocol == "https" || matches!(&proxy, Some(Ok(proxy)) if proxy.scheme() == "https");
        let checked = if is_secure { transport.check_identity() } else { Ok(()) };
        let is_address = !matches!(proxy, Some(Err(_)));
        if self.proxy.is_none() && uri.is_some() && !(is_address && checked.is_ok()) {
            return Err(Error::new(format!("Invalid system {protocol}_proxy")).into());
        }
        checked?;
        match uri.filter(|_| !is_address) {
            Some(uri) => Err(Unusable::Address(uri)),
            None => Ok(transport),
        }
    }
}

impl Transport {
    /// Whether requests to this address go this way. If not, Node.js reaches them by itself, which
    /// means without the proxy, the client certificate, `--cacert` and `--insecure`.
    pub fn is_for(&self, url: &Url) -> bool {
        self.only.is_none_or(|protocol| protocol == url.scheme())
    }

    pub fn proxy_for(&self, url: &Url) -> Option<String> {
        if let Some(p) = &self.proxy {
            return should_use_proxy(url, &p.bypass).then(|| p.uri.clone());
        }
        let (http, https, none) = self.system.as_ref()?;
        let uri = if url.scheme() == "https" { https } else { http };
        uri.clone().filter(|_| should_use_proxy(url, none))
    }

    /// Whether the client certificate can be used.
    pub fn check_identity(&self) -> Result<(), Error> {
        self.identity.as_ref().map_or(Ok(()), |identity| identity.own().map(drop))
    }
}
