//! VCF Operations for logs (`collect --source logs`, API v2 on port 443 or 9543): version, the
//! cluster virtual IPs and nodes, time (NTP) settings, authentication providers, vCenter
//! integrations, the VCF Operations integration, log forwarders, licenses, content packs,
//! agent groups and user groups.
//!
//! Sign-in: `POST /api/v2/sessions` (`PROVIDER\user` picks an authentication provider such as
//! ActiveDirectory or vIDM; a plain name signs in to Local).

use super::{epoch_ms, finding, provider_user, Client, Ctx, Data, Paging};
use crate::cell::Cell;
use crate::input::Target;
use crate::jsheet::{arr, at, boolean, first, int, join, text, Built};
use crate::log::Log;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::sync::Arc;

pub const TEMPLATE: &str = "fqdn,ip,username,password,port\n\
# collect with --source logs; VCF Operations for logs (cluster VIP), port 443 (or 9543); ActiveDirectory\\user or vIDM\\user for a directory account\n\
logs.example.local,10.0.0.90,admin,ChangeMe!\n";

pub async fn login(t: &Target, http: &reqwest::Client, log: Arc<Log>) -> Result<Client> {
    let mut c = Client::new(http, t, log);
    let (provider, user) = provider_user(&t.username);
    let r = http
        .post(format!("{}/api/v2/sessions", c.base))
        .header("Accept", "application/json")
        .json(&json!({"username": user, "password": t.password, "provider": provider.unwrap_or("Local")}))
        .send()
        .await
        .map_err(|e| anyhow!("cannot reach VCF Operations for logs: {}", c.explain(&e)))?;
    let st = r.status().as_u16();
    let body: Value = r.json().await.unwrap_or(Value::Null);
    match st {
        200..=299 => {}
        400 | 401 | 403 => bail!("login failed for {}: wrong user name, password or authentication provider (a directory account signs in as PROVIDER\\user) {}", t.username, text(body.get("errorMessage"))),
        404 => bail!("{}/api/v2/sessions answered HTTP 404: this does not look like VCF Operations for logs (try port 9543)", c.base),
        _ => bail!("login failed for {}: HTTP {st} {}", t.username, text(body.get("errorMessage"))),
    }
    let sid = text(body.get("sessionId"));
    if sid.is_empty() {
        bail!("login answered without a session: this does not look like VCF Operations for logs");
    }
    c.header("Authorization", format!("Bearer {sid}"));
    let ver = c.value("version", "/api/v2/version").await.unwrap_or(Value::Null);
    c.version = text(ver.get("version"));
    c.info = ver;
    Ok(c)
}

pub async fn check(c: &Client) -> String {
    let vc = super::count_of(c, "vCenter integrations", "/api/v2/vsphere", Paging::One("vCenterServers")).await;
    let fw = super::count_of(c, "log forwarders", "/api/v2/log-forwarder", Paging::One("")).await;
    format!("{vc}, {fw}")
}

/// The first array of an object (answers that wrap one list under a name).
fn first_array(v: &Value) -> Vec<Value> {
    match v {
        Value::Array(a) => a.clone(),
        Value::Object(m) => m.values().find_map(|x| x.as_array().cloned()).unwrap_or_default(),
        _ => Vec::new(),
    }
}

pub async fn fetch(c: &Client) -> Data {
    let mut d = Data::default();
    d.set_obj("version", c.info.clone());
    for (k, what, path) in [
        ("vips", "cluster virtual IPs", "/api/v2/cluster/vips"),
        ("cluster", "cluster", "/api/v1/cluster"),
        ("time", "time settings", "/api/v2/time/config"),
        ("providers", "authentication providers", "/api/v2/auth-providers"),
        ("vsphere", "vCenter integrations", "/api/v2/vsphere"),
        ("vrops", "VCF Operations integration", "/api/v2/vrops"),
        ("licenses", "licenses", "/api/v2/licenses"),
        ("ceip", "CEIP setting", "/api/v2/ceip"),
        ("ad", "Active Directory settings", "/api/v2/ad/config"),
    ] {
        if let Some(v) = c.value(what, path).await {
            d.set_obj(k, v);
        }
    }
    if let Some(v) = c.value("log forwarders", "/api/v2/log-forwarder?showDetails=true").await {
        d.set_list("forwarders", first_array(&v));
    }
    for (k, what, paths) in [
        ("content_packs", "content packs", ["/api/v2/contentpacks", "/api/v1/content/contentpack/list"]),
        ("agent_groups", "agent groups", ["/api/v2/agent/groups", "/api/v1/agent/groups"]),
        ("user_groups", "user groups", ["/api/v2/user-groups", "/api/v1/authgroups"]),
    ] {
        for p in paths {
            if let Some(v) = c.value(what, p).await {
                d.set_list(k, first_array(&v));
                break;
            }
        }
    }
    d.set_list("vcenters", arr(d.obj("vsphere"), "vCenterServers").into_iter().cloned().collect());
    d.set_list("vip_list", first_array(d.obj("vips")));
    d.set_list("nodes", arr(d.obj("cluster"), "nodes").into_iter().cloned().collect());
    d.set_list("license_list", arr(d.obj("licenses"), "licenses").into_iter().cloned().collect());
    d
}

pub fn counts(d: &Data) -> Vec<(&'static str, usize)> {
    vec![("vCenter integrations", d.list("vcenters").len()), ("log forwarders", d.list("forwarders").len()), ("content packs", d.list("content_packs").len())]
}

fn vrops_host(d: &Data) -> String {
    first(d.obj("vrops"), &["hostname", "vROpsConfig.hostname", "vropsHostname", "host"])
}

pub fn sheets(d: &Data, ctx: &Ctx) -> Vec<Built> {
    let mut out = Vec::new();
    let lic = d.obj("licenses");
    let site = json!({
        "version": text(at(d.obj("version"), "version")), "release": text(at(d.obj("version"), "releaseName")),
        "vips": join(&json!({"x": d.list("vip_list")}), "x", |v| first(v, &["fqdn", "ipAddress", "ip"])),
        "nodes": d.list("nodes").len(),
        "timeRef": text(at(d.obj("time"), "ntpConfig.timeReference")), "ntp": text(at(d.obj("time"), "ntpConfig.ntpServers")),
        "providers": text(at(d.obj("providers"), "providers")),
        "ad": at(d.obj("ad"), "enableAD"), "adDomain": text(at(d.obj("ad"), "domain")),
        "vcs": d.list("vcenters").len(), "vrops": vrops_host(d), "fw": d.list("forwarders").len(),
        "entitlement": text(lic.get("entitlementType")), "eval": at(lic, "entitlement.isEvaluationPeriod"),
        "ceip": first(d.obj("ceip"), &["feedback", "enabled", "ceipEnabled"]),
        "packs": d.list("content_packs").len(),
    });
    out.push(ctx.sheet_ordered("logsSite", &[site], |r, v| {
        r.s("VCF Operations for logs version", v, "version");
        r.s("Release", v, "release");
        r.s("Cluster VIPs", v, "vips");
        r.i("Nodes", v, "nodes");
        r.s("Time reference", v, "timeRef");
        r.s("NTP servers", v, "ntp");
        r.s("Authentication providers", v, "providers");
        r.b("Active Directory", v, "ad");
        r.s("Active Directory domain", v, "adDomain");
        r.i("vCenter integrations", v, "vcs");
        r.s("VCF Operations integration", v, "vrops");
        r.i("Log forwarders", v, "fw");
        r.s("License entitlement", v, "entitlement");
        r.b("Evaluation period", v, "eval");
        r.s("CEIP", v, "ceip");
        r.i("Content packs", v, "packs");
    }));

    out.push(ctx.sheet("logsVip", d.list("vip_list"), |r, v| {
        r.t("VIP", first(v, &["ipAddress", "ip"]));
        r.s("FQDN", v, "fqdn");
        r.t("Tags", text(v.get("tags")));
    }));

    out.push(ctx.sheet("logsNode", d.list("nodes"), |r, v| {
        r.t("Node", first(v, &["hostName", "hostname", "fqdn", "ipAddress"]));
        r.t("IP address", first(v, &["ipAddress", "ip"]));
        r.t("Role", first(v, &["role", "type"]));
        r.t("Status", first(v, &["status", "state"]));
        r.t("Version", first(v, &["version"]));
    }));

    out.push(ctx.sheet("logsVsphere", d.list("vcenters"), |r, v| {
        r.s("vCenter", v, "hostname");
        r.s("Account", v, "username");
        r.s("Syslog protocol", v, "syslogProtocol");
        r.b("ESX hosts configured", v, "esxiHostsConfigured");
        r.b("Configure new ESX hosts", v, "configureNewEsxiHostsAutomatically");
        r.b("vSphere events", v, "vsphereEventsEnabled");
        r.s("Target", v, "target");
        r.s("Collection status", v, "collectionStatus");
        r.s("Status details", v, "collectionStatusDetails");
        r.s("Tags", v, "userTags");
    }));

    out.push(ctx.sheet("logsForwarder", d.list("forwarders"), |r, v| {
        r.s("Forwarder", v, "name");
        r.s("Host", v, "host");
        r.i("Port", v, "port");
        r.s("Protocol", v, "protocol");
        r.b("SSL", v, "sslEnabled");
        r.i("Workers", v, "workerCount");
        r.s("Filter", v, "filter");
        r.t("Tags", text(v.get("tags")).replace("{", "").replace("}", ""));
        r.s("State", v, "forwarderStats.state");
        r.i("Logs forwarded", v, "forwarderStats.logsForwarded");
        r.i("Logs dropped", v, "forwarderStats.logsDropped");
    }));

    out.push(ctx.sheet("logsLicense", d.list("license_list"), |r, v| {
        r.s("License key", v, "licenseKey");
        r.s("Status", v, "status");
        r.s("Configuration", v, "configuration");
        r.s("Type", v, "typeEnum");
        r.i("Count", v, "count");
        r.b("Perpetual", v, "infinite");
        r.put("Expiry", true, Cell::date(epoch_ms(v.get("expirationDate")).and_then(crate::util::from_millis)));
        r.s("Error", v, "error");
    }));

    out.push(ctx.sheet("logsContentPack", d.list("content_packs"), |r, v| {
        r.t("Content pack", first(v, &["name", "contentPackName"]));
        r.t("Namespace", first(v, &["namespace"]));
        r.t("Version", first(v, &["contentVersion", "version"]));
        r.t("Author", first(v, &["author", "framework"]));
    }));

    out.push(ctx.sheet("logsAgentGroup", d.list("agent_groups"), |r, v| {
        r.t("Agent group", first(v, &["name", "groupName"]));
        r.t("Criteria", first(v, &["criteria", "filter"]));
        r.t("Agents", first(v, &["agentCount", "agents"]));
    }));

    out.push(ctx.sheet("logsUserGroup", d.list("user_groups"), |r, v| {
        r.t("Group", first(v, &["name", "groupName"]));
        r.t("Provider", first(v, &["provider", "authProvider"]));
        r.t("Domain", first(v, &["domain"]));
        r.t("Roles", first(v, &["roles", "groupIds", "roleIds"]));
    }));
    out
}

pub fn health(d: &Data, ctx: &Ctx) -> Vec<Value> {
    let mut h = Vec::new();
    if d.has("time") && text(at(d.obj("time"), "ntpConfig.ntpServers")).is_empty() {
        h.push(finding(ctx.server.clone(), "Time", "Warning", "no NTP servers are configured"));
    }
    for v in d.list("vcenters") {
        let s = text(v.get("collectionStatus"));
        if !s.is_empty() && !matches!(s.to_ascii_lowercase().as_str(), "collecting" | "ok" | "success") {
            h.push(finding(text(v.get("hostname")), "vCenter integration", "Warning", format!("collection status {s} {}", text(v.get("collectionStatusDetails"))).trim().to_string()));
        }
    }
    for f in d.list("forwarders") {
        let dropped = int(at(f, "forwarderStats.logsDropped")).unwrap_or(0);
        if dropped > 0 {
            h.push(finding(text(f.get("name")), "Log forwarder", "Warning", format!("{dropped} logs dropped")));
        }
    }
    for l in d.list("license_list") {
        let s = text(l.get("status"));
        if !s.is_empty() && !s.eq_ignore_ascii_case("Active") {
            h.push(finding(text(l.get("licenseKey")), "License", "Warning", format!("license status {s} {}", text(l.get("error"))).trim().to_string()));
        }
    }
    if boolean(at(d.obj("licenses"), "entitlement.isEvaluationPeriod")) == Some(true) {
        h.push(finding(ctx.server.clone(), "License", "Info", "running in the evaluation period"));
    }
    if d.has("vrops") && vrops_host(d).is_empty() {
        h.push(finding(ctx.server.clone(), "Integration", "Info", "not integrated with VCF Operations"));
    }
    h
}
