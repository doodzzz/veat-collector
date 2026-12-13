//! vSphere Web Services (vim25 SOAP) client: just what the collector needs.

use crate::log::Log;
use crate::xml::{self, esc, Node};
use anyhow::{anyhow, Context, Result};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct TlsOptions {
    pub bypass: bool,
    pub ca_bundle: Vec<std::path::PathBuf>,
    /// Honour HTTPS_PROXY/NO_PROXY from the environment (default: connect directly).
    pub env_proxy: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MoRef {
    pub ty: String,
    pub id: String,
}

impl MoRef {
    pub fn new(ty: &str, id: &str) -> MoRef {
        MoRef { ty: ty.to_string(), id: id.to_string() }
    }
    pub fn from_node(n: &Node) -> Option<MoRef> {
        let ty = n.mtype.clone().or_else(|| n.xtype.clone())?;
        if n.text.is_empty() {
            return None;
        }
        Some(MoRef { ty, id: n.text.clone() })
    }
    pub fn xml(&self, tag: &str) -> String {
        format!("<{tag} type=\"{}\">{}</{tag}>", esc(&self.ty), esc(&self.id))
    }
}

/// A SOAP fault returned by vCenter.
#[derive(Debug)]
pub struct Fault {
    pub method: String,
    pub fault_type: String,
    pub message: String,
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} failed: {} ({})", self.method, self.message, self.fault_type)
    }
}
impl std::error::Error for Fault {}

pub struct ObjectContent {
    pub obj: MoRef,
    pub props: Vec<Node>, // each node: name = property path, children/text = value
    pub missing: Vec<(String, String)>,
}

impl ObjectContent {
    pub fn get(&self, path: &str) -> Option<&Node> {
        self.props.iter().find(|n| n.name == path)
    }
    pub fn s(&self, path: &str) -> Option<&str> {
        self.get(path).map(|n| n.text.as_str())
    }
    pub fn string(&self, path: &str) -> Option<String> {
        self.s(path).map(|s| s.to_string())
    }
    pub fn take(&mut self, path: &str) -> Option<Node> {
        let i = self.props.iter().position(|n| n.name == path)?;
        Some(self.props.swap_remove(i))
    }
}

#[derive(Clone, Debug, Default)]
pub struct About {
    pub name: String,
    pub full_name: String,
    pub vendor: String,
    pub version: String,
    pub patch_level: String,
    pub build: String,
    pub os_type: String,
    pub product_line_id: String,
    pub api_type: String,
    pub api_version: String,
    pub instance_uuid: String,
    pub license_product_name: String,
    pub license_product_version: String,
}

#[derive(Clone, Debug, Default)]
pub struct ServiceContent {
    pub root_folder: Option<MoRef>,
    pub property_collector: Option<MoRef>,
    pub view_manager: Option<MoRef>,
    pub session_manager: Option<MoRef>,
    pub authorization_manager: Option<MoRef>,
    pub custom_fields_manager: Option<MoRef>,
    pub license_manager: Option<MoRef>,
    pub about: About,
}

pub struct Vim {
    pub http: reqwest::Client,
    pub base: String, // https://host:port
    action: RwLock<String>,
    pub log: Arc<Log>,
    pub sc: RwLock<ServiceContent>,
    pub calls: std::sync::atomic::AtomicU64,
    pub bytes: std::sync::atomic::AtomicU64,
    /// Value of the vmware_soap_session cookie after Login.
    pub session_cookie: RwLock<String>,
}

pub fn build_http(
    host: &str,
    port: u16,
    ip: Option<IpAddr>,
    tls: &TlsOptions,
    request_timeout: Duration,
) -> Result<reqwest::Client> {
    build_http_with(host, port, ip, tls, request_timeout, &[])
}

/// Like `build_http`, also trusting `extra` certificates (PEM text, or base64 DER) when
/// certificates are verified: the chain a trusted server (VCF Operations) hands over for a
/// service it fronts.
pub fn build_http_with(
    host: &str,
    port: u16,
    ip: Option<IpAddr>,
    tls: &TlsOptions,
    request_timeout: Duration,
    extra: &[String],
) -> Result<reqwest::Client> {
    let mut b = reqwest::Client::builder()
        .cookie_store(true)
        .gzip(true)
        .connect_timeout(Duration::from_secs(20))
        .timeout(request_timeout)
        .pool_idle_timeout(Duration::from_secs(60))
        .tcp_keepalive(Duration::from_secs(30))
        .user_agent(concat!("veat-collector/", env!("CARGO_PKG_VERSION")));
    if !tls.env_proxy {
        b = b.no_proxy();
    }
    if let Some(ip) = ip
        && host.parse::<IpAddr>().is_err() {
            // Connect to the IP while TLS (SNI / certificate name) and Host use the FQDN.
            b = b.resolve(host, SocketAddr::new(ip, port));
        }
    if tls.bypass {
        b = b.danger_accept_invalid_certs(true).danger_accept_invalid_hostnames(true);
    } else {
        for path in &tls.ca_bundle {
            let pem = std::fs::read(path).with_context(|| format!("cannot read CA bundle {}", path.display()))?;
            let certs = reqwest::Certificate::from_pem_bundle(&pem)
                .with_context(|| format!("{} is not a PEM certificate bundle", path.display()))?;
            if certs.is_empty() {
                return Err(anyhow!("{} contains no PEM certificates", path.display()));
            }
            for c in certs {
                b = b.add_root_certificate(c);
            }
        }
        for x in extra {
            for d in crate::jsheet::cert_ders(x) {
                if let Ok(c) = reqwest::Certificate::from_der(&d) {
                    b = b.add_root_certificate(c);
                }
            }
        }
    }
    Ok(b.build()?)
}

/// Turn a reqwest error into a sentence an operator can act on.
pub fn explain_http_error(e: &reqwest::Error, host: &str, port: u16) -> String {
    let mut chain = format!("{e}");
    let mut src: Option<&dyn std::error::Error> = std::error::Error::source(e);
    while let Some(s) = src {
        chain.push_str(" <- ");
        chain.push_str(&s.to_string());
        src = s.source();
    }
    let low = chain.to_lowercase();
    let hint = if low.contains("notvalidforname") || low.contains("not valid for name") {
        format!("TLS certificate of {host} does not match the name used to connect; put the name the certificate was issued to in the CSV 'fqdn' column (the 'ip' column is still used to connect) or use --bypass-ssl-check")
    } else if low.contains("unknownissuer") || low.contains("unknown issuer") || (low.contains("certificate") && low.contains("invalid peer")) {
        format!(
            "TLS certificate of {host} is not trusted. Download the vCenter root CA (https://{host}/certs/download.zip), \
             pass it with --ca-bundle <file.pem>, or use --bypass-ssl-check (not recommended)"
        )
    } else if low.contains("expired") {
        format!("TLS certificate of {host} has expired; renew it or use --bypass-ssl-check")
    } else if low.contains("dns error") || low.contains("failed to lookup") || low.contains("name or service not known") || low.contains("no address") {
        format!("cannot resolve {host}: add the vCenter IP address to the CSV 'ip' column or fix DNS on this machine")
    } else if low.contains("connection refused") {
        format!("connection refused by {host}:{port}: check the address and that port {port} is open")
    } else if e.is_timeout() || low.contains("timed out") {
        format!("timed out talking to {host}:{port}: check routing/firewalls, or raise --timeout for very large vCenters")
    } else if low.contains("no route") || low.contains("network is unreachable") || low.contains("host is unreachable") {
        format!("network unreachable for {host}:{port}: check routing and firewalls")
    } else if low.contains("connection reset") || low.contains("connection closed") || low.contains("broken pipe") {
        format!("connection to {host}:{port} was reset (proxy, load balancer or vCenter restart?)")
    } else {
        format!("HTTPS request to {host}:{port} failed")
    };
    format!("{hint} [{chain}]")
}

pub fn explain_fault(f: &Fault) -> String {
    let hint = match f.fault_type.as_str() {
        "InvalidLogin" | "InvalidLoginFault" => "incorrect user name or password (or the account is locked/expired)",
        "NoPermission" | "NoPermissionFault" => "the account lacks a privilege for this call; assign the Read-only role at the vCenter root with 'Propagate to children'",
        "NotAuthenticated" | "NotAuthenticatedFault" => "the session is not authenticated (expired or logged out)",
        "InvalidProperty" | "InvalidPropertyFault" => "vCenter rejected a property name (unsupported vSphere version?)",
        "RequestCanceled" => "vCenter cancelled the request",
        "InvalidRequest" | "InvalidRequestFault" => "vCenter could not process the request (likely an unsupported or non-vCenter endpoint)",
        _ => "",
    };
    if hint.is_empty() {
        f.to_string()
    } else {
        format!("{f} — {hint}")
    }
}

impl Vim {
    pub fn new(http: reqwest::Client, host: &str, port: u16, log: Arc<Log>) -> Vim {
        let base = if port == 443 { format!("https://{host}") } else { format!("https://{host}:{port}") };
        Vim {
            http,
            base,
            action: RwLock::new("urn:vim25/6.5".to_string()),
            log,
            sc: RwLock::new(ServiceContent::default()),
            calls: Default::default(),
            bytes: Default::default(),
            session_cookie: RwLock::new(String::new()),
        }
    }

    pub fn set_api_version(&self, v: &str) {
        if !v.is_empty() {
            *self.action.write().unwrap() = format!("urn:vim25/{v}");
        }
    }

    /// Invoke a vim25 method. `inner` is the XML inside the method element.
    pub async fn call(&self, method: &str, inner: &str) -> Result<Node> {
        let action = self.action.read().unwrap().clone();
        self.call_at("/sdk", "urn:vim25", &action, "", method, inner).await
    }

    /// Invoke a method on another SOAP endpoint of vCenter that shares the session (vSAN
    /// management at /vsanHealth, storage policies at /pbm/sdk): its path, namespace,
    /// SOAPAction and an optional SOAP header.
    pub async fn call_at(&self, path: &str, ns: &str, action: &str, header: &str, method: &str, inner: &str) -> Result<Node> {
        let head = if header.is_empty() { String::new() } else { format!("<soapenv:Header>{header}</soapenv:Header>") };
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><soapenv:Envelope xmlns:soapenv=\"http://schemas.xmlsoap.org/soap/envelope/\" \
             xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">{head}<soapenv:Body>\
             <{method} xmlns=\"{ns}\">{inner}</{method}></soapenv:Body></soapenv:Envelope>"
        );
        let url = format!("{}{path}", self.base);
        let mut attempt = 0;
        loop {
            attempt += 1;
            let started = Instant::now();
            let resp = self
                .http
                .post(&url)
                .header("Content-Type", "text/xml; charset=utf-8")
                .header("SOAPAction", action)
                .body(body.clone())
                .send()
                .await;
            let resp = match resp {
                Ok(r) => r,
                Err(e) => {
                    let chain = {
                        let mut c = format!("{e}");
                        let mut src: Option<&dyn std::error::Error> = std::error::Error::source(&e);
                        while let Some(x) = src {
                            c.push_str(&x.to_string());
                            src = x.source();
                        }
                        c.to_lowercase()
                    };
                    // Certificate, DNS and refused connections do not heal by retrying.
                    let permanent = chain.contains("certificate") || chain.contains("dns error") || chain.contains("connection refused");
                    let retryable = !permanent && (e.is_connect() || e.is_timeout() || e.is_request());
                    if retryable && attempt < 3 && method != "Login" {
                        self.log.warn(format!("{method}: transport error (attempt {attempt}/3), retrying: {e}"));
                        tokio::time::sleep(Duration::from_secs(2 * attempt as u64)).await;
                        continue;
                    }
                    return Err(anyhow!(e));
                }
            };
            let status = resp.status();
            if method == "Login" {
                // The session cookie, for the endpoints that want it in a SOAP header (PBM).
                if let Some(c) = resp.headers().get_all("set-cookie").iter().filter_map(|h| h.to_str().ok()).find(|c| c.starts_with("vmware_soap_session")) {
                    let v = c.split(';').next().unwrap_or("").split_once('=').map(|x| x.1).unwrap_or("").trim_matches('"').to_string();
                    *self.session_cookie.write().unwrap() = v;
                }
            }
            let bytes = resp.bytes().await?;
            self.calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.bytes.fetch_add(bytes.len() as u64, std::sync::atomic::Ordering::Relaxed);
            self.log.debug(format!(
                "SOAP {method} -> HTTP {} {} bytes in {} ms",
                status.as_u16(),
                bytes.len(),
                started.elapsed().as_millis()
            ));
            if std::env::var_os("VEAT_COLLECTOR_TRACE").is_some() {
                // Support aid: raw SOAP responses (never requests, which may carry the password).
                let n = bytes.len().min(65536);
                self.log.debug(format!("TRACE {method} response: {}", String::from_utf8_lossy(&bytes[..n])));
            }
            if (status.as_u16() == 503 || status.as_u16() == 502) && attempt < 3 {
                self.log.warn(format!("{method}: HTTP {status} (attempt {attempt}/3), retrying"));
                tokio::time::sleep(Duration::from_secs(3 * attempt as u64)).await;
                continue;
            }
            let looks_xml = bytes.iter().take(64).any(|&c| c == b'<');
            if !looks_xml {
                let snippet = String::from_utf8_lossy(&bytes[..bytes.len().min(300)]).to_string();
                return Err(anyhow!(
                    "{method}: HTTP {status} from {url} is not a SOAP response (is this a vCenter Server?): {snippet}"
                ));
            }
            let doc = xml::parse(&bytes).with_context(|| format!("{method}: cannot parse the SOAP response"))?;
            let body = doc.child("Body").ok_or_else(|| anyhow!("{method}: SOAP response has no Body (HTTP {status})"))?;
            if let Some(f) = body.child("Fault") {
                let message = f.s("faultstring").unwrap_or("").trim().to_string();
                let detail_ty = f
                    .child("detail")
                    .and_then(|d| d.children.first())
                    .map(|d| d.xtype.clone().unwrap_or_else(|| d.name.trim_end_matches("Fault").to_string()))
                    .unwrap_or_else(|| "SoapFault".to_string());
                return Err(anyhow!(Fault { method: method.to_string(), fault_type: detail_ty, message }));
            }
            if !status.is_success() {
                return Err(anyhow!("{method}: HTTP {status}"));
            }
            let resp_name = format!("{method}Response");
            return body
                .children
                .iter()
                .find(|c| c.name == resp_name)
                .cloned()
                .ok_or_else(|| anyhow!("{method}: response element missing"));
        }
    }

    pub async fn retrieve_service_content(&self) -> Result<ServiceContent> {
        let r = self.call("RetrieveServiceContent", "<_this type=\"ServiceInstance\">ServiceInstance</_this>").await?;
        let rv = r.child("returnval").ok_or_else(|| anyhow!("RetrieveServiceContent: empty"))?;
        let mo = |n: &str| rv.child(n).and_then(MoRef::from_node);
        let a = rv.child("about").cloned().unwrap_or_default();
        let gs = |n: &str| a.string(n).unwrap_or_default();
        let sc = ServiceContent {
            root_folder: mo("rootFolder"),
            property_collector: mo("propertyCollector"),
            view_manager: mo("viewManager"),
            session_manager: mo("sessionManager"),
            authorization_manager: mo("authorizationManager"),
            custom_fields_manager: mo("customFieldsManager"),
            license_manager: mo("licenseManager"),
            about: About {
                name: gs("name"),
                full_name: gs("fullName"),
                vendor: gs("vendor"),
                version: gs("version"),
                patch_level: gs("patchLevel"),
                build: gs("build"),
                os_type: gs("osType"),
                product_line_id: gs("productLineId"),
                api_type: gs("apiType"),
                api_version: gs("apiVersion"),
                instance_uuid: gs("instanceUuid"),
                license_product_name: gs("licenseProductName"),
                license_product_version: gs("licenseProductVersion"),
            },
        };
        self.set_api_version(&sc.about.api_version);
        *self.sc.write().unwrap() = sc.clone();
        Ok(sc)
    }

    fn sc_ref(&self, f: impl Fn(&ServiceContent) -> Option<MoRef>, what: &str) -> Result<MoRef> {
        f(&self.sc.read().unwrap()).ok_or_else(|| anyhow!("vCenter service content has no {what}"))
    }

    pub async fn login(&self, user: &str, password: &str) -> Result<Node> {
        let sm = self.sc_ref(|s| s.session_manager.clone(), "SessionManager")?;
        let r = self
            .call(
                "Login",
                &format!("{}<userName>{}</userName><password>{}</password>", sm.xml("_this"), esc(user), esc(password)),
            )
            .await?;
        r.child("returnval").cloned().ok_or_else(|| anyhow!("Login: empty response"))
    }

    pub async fn logout(&self) {
        if let Ok(sm) = self.sc_ref(|s| s.session_manager.clone(), "SessionManager") {
            match self.call("Logout", &sm.xml("_this")).await {
                Ok(_) => self.log.debug("logged out"),
                Err(e) => self.log.debug(format!("logout: {e}")),
            }
        }
    }

    pub async fn create_container_view(&self, container: &MoRef, types: &[&str], recursive: bool) -> Result<MoRef> {
        let vm = self.sc_ref(|s| s.view_manager.clone(), "ViewManager")?;
        let mut inner = vm.xml("_this");
        inner.push_str(&container.xml("container"));
        for t in types {
            inner.push_str(&format!("<type>{t}</type>"));
        }
        inner.push_str(&format!("<recursive>{recursive}</recursive>"));
        let r = self.call("CreateContainerView", &inner).await?;
        r.child("returnval").and_then(MoRef::from_node).ok_or_else(|| anyhow!("CreateContainerView: no view returned"))
    }

    pub async fn destroy_view(&self, view: &MoRef) {
        let _ = self.call("DestroyView", &view.xml("_this")).await;
    }

    fn prop_spec(ty: &str, paths: &[&str]) -> String {
        let mut s = format!("<propSet><type>{ty}</type>");
        if paths.is_empty() {
            s.push_str("<all>true</all>");
        } else {
            s.push_str("<all>false</all>");
            for p in paths {
                s.push_str(&format!("<pathSet>{p}</pathSet>"));
            }
        }
        s.push_str("</propSet>");
        s
    }

    /// Retrieve `paths` of every object of `ty` in a container view; `f` sees each object as pages arrive.
    pub async fn retrieve_view<F>(&self, view: &MoRef, ty: &str, paths: &[&str], page: u32, f: F) -> Result<usize>
    where
        F: FnMut(ObjectContent) -> Result<()>,
    {
        let spec = format!(
            "{}<objectSet>{}<skip>true</skip><selectSet xsi:type=\"TraversalSpec\"><name>traverseView</name><type>ContainerView</type><path>view</path><skip>false</skip></selectSet></objectSet>",
            Self::prop_spec(ty, paths),
            view.xml("obj")
        );
        self.retrieve_spec(&spec, page, f).await
    }

    /// Retrieve `paths` of an explicit list of objects of one type.
    pub async fn retrieve_objects<F>(&self, objs: &[MoRef], ty: &str, paths: &[&str], page: u32, f: F) -> Result<usize>
    where
        F: FnMut(ObjectContent) -> Result<()>,
    {
        if objs.is_empty() {
            return Ok(0);
        }
        let mut spec = Self::prop_spec(ty, paths);
        for o in objs {
            spec.push_str(&format!("<objectSet>{}<skip>false</skip></objectSet>", o.xml("obj")));
        }
        self.retrieve_spec(&spec, page, f).await
    }

    pub async fn retrieve_one(&self, obj: &MoRef, paths: &[&str]) -> Result<Option<ObjectContent>> {
        let mut out = None;
        self.retrieve_objects(std::slice::from_ref(obj), &obj.ty, paths, 10, |o| {
            out = Some(o);
            Ok(())
        })
        .await?;
        Ok(out)
    }

    async fn retrieve_spec<F>(&self, spec: &str, page: u32, mut f: F) -> Result<usize>
    where
        F: FnMut(ObjectContent) -> Result<()>,
    {
        let pc = self.sc_ref(|s| s.property_collector.clone(), "PropertyCollector")?;
        let inner = format!("{}<specSet>{spec}</specSet><options><maxObjects>{page}</maxObjects></options>", pc.xml("_this"));
        let mut resp = self.call("RetrievePropertiesEx", &inner).await?;
        let mut n = 0usize;
        loop {
            let Some(mut rv) = resp.children.drain(..).find(|c| c.name == "returnval") else { break };
            let token = rv.string("token");
            for o in rv.children.drain(..).filter(|c| c.name == "objects") {
                if let Some(oc) = to_object_content(o) {
                    n += 1;
                    f(oc)?;
                }
            }
            match token {
                Some(t) if !t.is_empty() => {
                    resp = self
                        .call("ContinueRetrievePropertiesEx", &format!("{}<token>{}</token>", pc.xml("_this"), esc(&t)))
                        .await?;
                }
                _ => break,
            }
        }
        Ok(n)
    }

    /// Call a method on an object and return its `returnval` children.
    pub async fn invoke(&self, method: &str, this: &MoRef, args: &str) -> Result<Vec<Node>> {
        let r = self.call(method, &format!("{}{}", this.xml("_this"), args)).await?;
        Ok(r.children.into_iter().filter(|c| c.name == "returnval").collect())
    }
}

fn to_object_content(mut o: Node) -> Option<ObjectContent> {
    let obj = o.child("obj").and_then(MoRef::from_node)?;
    let mut props = Vec::new();
    let mut missing = Vec::new();
    for c in o.children.drain(..) {
        match c.name.as_str() {
            "propSet" => {
                let mut c = c;
                let name = c.string("name").unwrap_or_default();
                if let Some(pos) = c.children.iter().position(|x| x.name == "val") {
                    let mut v = c.children.swap_remove(pos);
                    v.name = name;
                    props.push(v);
                }
            }
            "missingSet" => {
                let path = c.string("path").unwrap_or_default();
                let fault = c
                    .child("fault")
                    .and_then(|f| f.child("fault"))
                    .and_then(|f| f.xtype.clone())
                    .unwrap_or_else(|| "unknown".into());
                missing.push((path, fault));
            }
            _ => {}
        }
    }
    Some(ObjectContent { obj, props, missing })
}

/// Compare dotted API versions ("8.0.3.0" >= "7.0.2").
pub fn api_at_least(have: &str, want: &str) -> bool {
    let p = |s: &str| s.split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    let (a, b) = (p(have), p(want));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions() {
        assert!(super::api_at_least("8.0.3.0", "7.0.2"));
        assert!(super::api_at_least("7.0.2.0", "7.0.2"));
        assert!(!super::api_at_least("6.7.3", "7.0"));
    }
}
