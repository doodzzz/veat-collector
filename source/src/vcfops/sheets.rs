//! The VCF Operations workbook: the fleet (instances, domains, deployed components and their
//! versions, management services), certificates and passwords with their state, password
//! policies and compliance, the VCF integration's inventory, vcfopsHealth and vcfopsMetaData.
//! Every sheet ends with `VCF Operations`, the VCF Operations the row comes from.

use super::fetch::Data;
use crate::anon::Anon;
use crate::cell::Cell;
use crate::jsheet::{at, boolean, first, int, text, Built};
use serde_json::{json, Value};
use std::collections::HashMap;

const DAY_MS: i64 = 86_400_000;

pub struct Ctx<'a> {
    pub anon: Option<&'a Anon>,
    /// host:port of VCF Operations.
    pub server: String,
    pub version: String,
    /// A certificate expiring within this many days is reported.
    pub cert_warn_days: u32,
    /// A password expiring within this many days is reported.
    pub password_warn_days: u32,
    /// Collection time, epoch ms (days left are counted from it).
    pub now_ms: i64,
}

impl Ctx<'_> {
    fn host(&self, n: &str) -> String {
        match self.anon {
            Some(a) if !n.is_empty() => a.host(n),
            _ => n.to_string(),
        }
    }
    fn ip(&self, n: &str) -> String {
        match self.anon {
            Some(a) if !n.is_empty() => a.ip_list(n),
            _ => n.to_string(),
        }
    }
    /// Text that names an ESX host (a certificate subject, say): its name replaced by the pseudonym.
    fn esx_text(&self, s: &str, host: &str) -> String {
        match self.anon {
            Some(a) if !host.is_empty() && !s.is_empty() => {
                let p = a.host(host);
                let mut out = s.replace(host, &p);
                if let Some(short) = host.split('.').next().filter(|x| x.len() > 2 && *x != host && host.parse::<std::net::IpAddr>().is_err()) {
                    out = out.replace(short, p.split('.').next().unwrap_or(&p));
                }
                out
            }
            _ => s.to_string(),
        }
    }
    /// Whole days from now to `ms` (negative = past).
    fn days_to(&self, ms: Option<i64>) -> Option<i64> {
        ms.filter(|x| *x > 0).map(|x| {
            let diff = x - self.now_ms;
            // Whole days, rounded toward zero; anything already past counts as at least one day.
            if diff < 0 { (diff / DAY_MS).min(-1) } else { diff / DAY_MS }
        })
    }
}

pub type R<'a, 'c> = crate::jsheet::R<'a, Ctx<'c>>;

fn sheet<'c, F: Fn(&mut R<'_, 'c>, &Value)>(name: &'static str, items: &[Value], ctx: &Ctx<'c>, f: F) -> Built {
    crate::jsheet::build(name, items, ctx, true, ("VCF Operations", &ctx.server), f)
}

/// Keeps the order of `items`.
fn sheet_ordered<'c, F: Fn(&mut R<'_, 'c>, &Value)>(name: &'static str, items: &[Value], ctx: &Ctx<'c>, f: F) -> Built {
    crate::jsheet::build(name, items, ctx, false, ("VCF Operations", &ctx.server), f)
}

/// Host of a URL or address ("https://vc01.example.local/sdk" -> "vc01.example.local").
pub fn host_of(s: &str) -> String {
    let t = s.trim();
    let t = t.split_once("://").map(|x| x.1).unwrap_or(t);
    let t = t.split(['/', '?']).next().unwrap_or("");
    let t = if let Some(rest) = t.strip_prefix('[') { rest.split(']').next().unwrap_or("") } else { t.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map(|x| x.0).unwrap_or(t) };
    t.to_lowercase()
}

fn yes_no(b: Option<bool>) -> &'static str {
    match b {
        Some(true) => "Yes",
        Some(false) => "No",
        None => "",
    }
}

fn scope_name(s: &str) -> &str {
    match s {
        "FLEET" => "Fleet",
        "INSTANCE" => "Instance",
        "MANAGEMENT" => "VCF Management",
        x => x,
    }
}

fn deployment_name(s: &str) -> &str {
    match s {
        "VSP" => "VCF Services Runtime",
        "OVA" => "Appliance",
        x => x,
    }
}

/// Display name of a Fleet Lifecycle component type (when it gives no description).
pub fn component_type_name(t: &str) -> &str {
    match t {
        "OPS" => "VCF Operations",
        "OPS_DATA_PLATFORM" => "VCF Operations data platform",
        "VCFA" => "VCF Automation",
        "OPS_NETWORKS" => "VCF Operations for networks",
        "OPS_NETWORKS_COLLECTOR" => "VCF Operations for networks collector",
        "VIDB" => "VCF Identity Broker",
        "VSP" => "VCF Services Runtime",
        "VCF_FLEET_LCM" => "Fleet Lifecycle",
        "VCF_SDDC_LCM" => "SDDC Lifecycle",
        "VCF_FLEET_DEPOT" => "Software Depot",
        "OPS_LOGS" => "Log Management",
        "SALT_RAAS" => "Salt RaaS",
        "SALT" => "Salt Master",
        "TELEMETRY_ACCEPTOR" => "Telemetry",
        "VCFMS_METRICS_STORE" => "Real-time Metrics",
        "VCF_OPS_CLOUD_PROXY" => "VCF Operations cloud proxy",
        "VCD_MIGRATOR" => "VCD Migrator",
        "VCF_SERVICE_VSAN_BACKEND" => "vSAN backend service",
        x => x,
    }
}

fn component_name(c: &Value) -> String {
    let d = text(c.get("componentTypeDescription"));
    if d.is_empty() { component_type_name(&text(c.get("componentType"))).to_string() } else { d }
}

fn ms_of(v: &Value, path: &str) -> Option<i64> {
    int(at(v, path)).filter(|x| *x > 0)
}

/// Expired / Expiring / OK for a date in epoch ms.
fn expiry_state(ctx: &Ctx, ms: Option<i64>, warn: u32) -> &'static str {
    match ctx.days_to(ms) {
        None => "",
        Some(d) if d < 0 => "Expired",
        Some(d) if d <= warn as i64 => "Expiring",
        Some(_) => "OK",
    }
}

/// Names and links between the pieces: instances, domains.
struct Map {
    /// sddcLcmId -> instance name
    instance_of_lcm: HashMap<String, String>,
    /// domainId -> (instance, domain name)
    domain: HashMap<String, (String, String)>,
    /// adapter instance id -> name
    adapter: HashMap<String, String>,
    /// one row per instance
    instances: Vec<Value>,
}

/// Inventory resource that carries `id` in its identifiers.
fn resource_with<'d>(d: &'d Data, id: &str) -> Option<&'d Value> {
    if id.is_empty() {
        return None;
    }
    d.inventory.iter().find(|r| r.pointer("/resourceKey/resourceIdentifiers").and_then(|x| x.as_array()).is_some_and(|ids| ids.iter().any(|i| text(i.get("value")) == id)))
}

fn build_map(d: &Data) -> Map {
    let adapter: HashMap<String, String> = d.adapters.iter().map(|a| (text(a.get("id")), text(a.pointer("/resourceKey/name")))).collect();
    // management vCenter host -> adapter id (an integration's domains name their vCenters)
    let mut adapter_of_vc: HashMap<String, String> = HashMap::new();
    for dm in &d.domains {
        adapter_of_vc.entry(host_of(&text(dm.get("vcUrl")))).or_insert_with(|| text(dm.get("integration")));
    }
    let mut instances = Vec::new();
    let mut used = std::collections::HashSet::new();
    let mut instance_of_lcm = HashMap::new();
    for l in &d.sddc_lcms {
        let vc = text(l.pointer("/vcenter/fqdn")).to_lowercase();
        let aid = adapter_of_vc.get(&vc).cloned().unwrap_or_default();
        let a = d.adapters.iter().find(|a| text(a.get("id")) == aid);
        if !aid.is_empty() {
            used.insert(aid.clone());
        }
        let name = first(l, &["sddcGroupName"]);
        let name = if !name.is_empty() { name } else if let Some(a) = a { text(a.pointer("/resourceKey/name")) } else { text(l.get("fqdn")) };
        instance_of_lcm.insert(text(l.get("id")), name.clone());
        instances.push(json!({"name": name, "lcm": l, "adapter": a, "mgmtVc": vc}));
    }
    for a in &d.adapters {
        let id = text(a.get("id"));
        if used.contains(&id) {
            continue;
        }
        let vc = d.domains.iter().filter(|dm| text(dm.get("integration")) == id).map(|dm| host_of(&text(dm.get("vcUrl")))).next().unwrap_or_default();
        instances.push(json!({"name": text(a.pointer("/resourceKey/name")), "lcm": null, "adapter": a, "mgmtVc": vc}));
    }
    let mut domain = HashMap::new();
    for dm in &d.domains {
        let aid = text(dm.get("integration"));
        let inst = instances.iter().find(|i| text(at(i, "adapter.id")) == aid).map(|i| text(i.get("name"))).unwrap_or_else(|| text(dm.get("integrationName")));
        let id = text(dm.get("domainId"));
        let name = resource_with(d, &id).map(|r| text(r.pointer("/resourceKey/name"))).unwrap_or_default();
        domain.insert(id, (inst, name));
    }
    Map { instance_of_lcm, domain, adapter, instances }
}

/// Sheet names and headers (`layout --source vcfops`).
pub fn layout() -> Vec<(&'static str, Vec<String>)> {
    let ctx = Ctx { anon: None, server: String::new(), version: String::new(), cert_warn_days: 30, password_warn_days: 14, now_ms: 0 };
    build(&Data::default(), &ctx).into_iter().map(|b| (b.name, b.headers)).collect()
}

/// Certificates and passwords that have expired or expire within the warning windows.
#[derive(Default, Debug, PartialEq)]
pub struct Expiry {
    pub certs_expired: usize,
    pub certs_expiring: usize,
    pub pw_expired: usize,
    pub pw_expiring: usize,
}

pub fn expiry(d: &Data, ctx: &Ctx) -> Expiry {
    let cert_days = |c: &Value| int(c.get("daysToExpire")).or_else(|| ctx.days_to(ms_of(c, "expiryDate")));
    let pw_days = |p: &Value| ctx.days_to(ms_of(p, "expiryDate"));
    Expiry {
        certs_expired: d.certificates.iter().filter(|c| cert_days(c).is_some_and(|x| x < 0)).count(),
        certs_expiring: d.certificates.iter().filter(|c| cert_days(c).is_some_and(|x| x >= 0 && x <= ctx.cert_warn_days as i64)).count(),
        pw_expired: d.passwords.iter().filter(|p| pw_days(p).is_some_and(|x| x < 0) || text(p.get("status")) == "EXPIRED").count(),
        pw_expiring: d.passwords.iter().filter(|p| pw_days(p).is_some_and(|x| x >= 0 && x <= ctx.password_warn_days as i64)).count(),
    }
}

pub fn build(d: &Data, ctx: &Ctx) -> Vec<Built> {
    let m = build_map(d);
    let mut out = Vec::new();
    let cert_days = |c: &Value| int(c.get("daysToExpire")).or_else(|| ctx.days_to(ms_of(c, "expiryDate")));
    let pw_days = |p: &Value| ctx.days_to(ms_of(p, "expiryDate"));
    let Expiry { certs_expired: n_expired_certs, certs_expiring: n_expiring_certs, pw_expired: n_expired_pw, pw_expiring: n_expiring_pw } = expiry(d, ctx);

    // ---------------- VCF Operations and the fleet
    let site = json!({
        "version": ctx.version, "node": text(d.node_status.get("status")), "roles": text(d.session.get("roles")),
        "fleet": first(&d.fleet, &["system.currentVersion", "version"]), "target": text(at(&d.fleet, "system.targetVersion")),
        "available": text(at(&d.fleet, "system.availableTargetVersions")), "up": at(&d.fleet, "health.up"), "fleetAddr": text(d.fleet.get("address")),
        "instances": m.instances.len(), "domains": d.domains.len(),
        "fleetComponents": d.components.iter().filter(|c| text(c.get("scope")) == "FLEET").count(),
        "instanceComponents": d.components.iter().filter(|c| text(c.get("scope")) == "INSTANCE").count(),
        "services": d.services.len(), "certs": d.certificates.len(), "certsExpired": n_expired_certs, "certsExpiring": n_expiring_certs,
        "pw": d.passwords.len(), "pwExpired": n_expired_pw, "pwExpiring": n_expiring_pw, "policies": d.policies.len(),
    });
    out.push(sheet("vcfopsSite", &[site], ctx, |r, v| {
        r.s("VCF Operations version", v, "version");
        r.s("Node status", v, "node");
        r.s("Fleet Lifecycle version", v, "fleet");
        r.s("Fleet Lifecycle target version", v, "target");
        r.s("Available target versions", v, "available");
        r.b("Fleet Lifecycle up", v, "up");
        r.s("Fleet Lifecycle address", v, "fleetAddr");
        r.i("VCF instances", v, "instances");
        r.i("Domains", v, "domains");
        r.i("Fleet components", v, "fleetComponents");
        r.i("Instance components", v, "instanceComponents");
        r.i("Management services", v, "services");
        r.i("Certificates", v, "certs");
        r.i("Expired certificates", v, "certsExpired");
        r.n(&format!("Certificates expiring within {} days", ctx.cert_warn_days), if v.is_null() { None } else { int(v.get("certsExpiring")) });
        r.i("Password accounts", v, "pw");
        r.i("Expired passwords", v, "pwExpired");
        r.n(&format!("Passwords expiring within {} days", ctx.password_warn_days), if v.is_null() { None } else { int(v.get("pwExpiring")) });
        r.i("Password policies", v, "policies");
        r.s("Roles of the account", v, "roles");
    }));
    out.push(sheet("vcfopsNodeService", &d.node_services, ctx, |r, v| {
        r.s("Service", v, "name");
        r.s("Health", v, "health");
        r.s("Details", v, "details");
        r.ms("Started", v, "startedOn");
        r.f("Uptime (hours)", int(v.get("uptime")).map(|x| x as f64 / 3_600_000.0));
        r.s("Started by", v, "startedBy");
    }));

    // ---------------- instances and domains
    out.push(sheet("vcfopsInstance", &m.instances, ctx, |r, v| {
        let l = v.get("lcm").unwrap_or(&Value::Null);
        let a = v.get("adapter").unwrap_or(&Value::Null);
        let aid = text(a.get("id"));
        let doms: Vec<&Value> = d.domains.iter().filter(|x| !aid.is_empty() && text(x.get("integration")) == aid).collect();
        r.s("Instance", v, "name");
        r.t("Primary", yes_no(boolean(l.get("isPrimary"))));
        r.s("SDDC group", l, "sddcGroupName");
        r.s("SDDC group FQDN", l, "sddcGroupFqdn");
        r.s("SDDC Lifecycle", l, "fqdn");
        r.s("Management vCenter", v, "mgmtVc");
        r.t("VCF Services Runtime", crate::jsheet::join(l, "vspClusters", |c| format!("{} ({})", text(c.get("fqdn")), text(c.get("type")).to_lowercase())));
        r.s("Software depot", l, "fleetDepot.fqdn");
        r.s("Status", l, "status");
        r.n("Domains", if v.is_null() { None } else { Some(doms.len() as i64) });
        r.n("Configured domains", if v.is_null() { None } else { Some(doms.iter().filter(|x| text(x.get("state")) == "Configured").count() as i64) });
        let full = |l: &Value| {
            if boolean(at(l, "backupConfig.fullSchedule.enabled")) != Some(true) {
                return if at(l, "backupConfig").is_some() { "Off".to_string() } else { String::new() };
            }
            format!("{} at {}", text(at(l, "backupConfig.fullSchedule.schedule.days")), text(at(l, "backupConfig.fullSchedule.schedule.startTime")))
        };
        r.t("Full backup", full(l));
        r.t("Incremental backup", match boolean(at(l, "backupConfig.incrementalSchedule.enabled")) {
            Some(true) => format!("every {} min", text(at(l, "backupConfig.incrementalSchedule.interval"))),
            Some(false) => "Off".into(),
            None => String::new(),
        });
        r.t("Backup retention", {
            let (n, days) = (text(at(l, "backupConfig.retention.maxBackups")), text(at(l, "backupConfig.retention.maxAgeBackups")));
            match (n.is_empty(), days.is_empty()) {
                (true, true) => String::new(),
                (false, true) => format!("{n} backups"),
                (true, false) => format!("{days} days"),
                (false, false) => format!("{n} backups, {days} days"),
            }
        });
        r.s("Backup storage", l, "backupConfig.storage");
        r.s("VCF integration", a, "resourceKey.name");
        r.s("Integration message", a, "messageFromAdapterInstance");
        r.ms("Last collected", a, "lastCollected");
        r.i("Resources collected", a, "numberOfResourcesCollected");
        r.ms("SDDC group certificate expires", l, "_groupCertExpiry");
        r.ms("Software depot certificate expires", l, "_depotCertExpiry");
    }));
    let doms: Vec<Value> = d
        .domains
        .iter()
        .map(|x| {
            let id = text(x.get("domainId"));
            let (inst, name) = m.domain.get(&id).cloned().unwrap_or_default();
            let mgmt = m.instances.iter().find(|i| text(i.get("name")) == inst).map(|i| text(i.get("mgmtVc"))).unwrap_or_default();
            let vc = host_of(&text(x.get("vcUrl")));
            let res = resource_with(d, &id);
            let certs: Vec<&Value> = d.certificates.iter().filter(|c| text(c.get("domainId")) == id && !id.is_empty()).collect();
            let pws: Vec<&Value> = d.passwords.iter().filter(|p| text(p.get("vcfDomainId")) == id && !id.is_empty()).collect();
            json!({
                "instance": inst, "id": id, "name": name, "vc": vc, "state": text(x.get("state")),
                "type": if vc.is_empty() { "" } else if vc == mgmt { "Management" } else { "Workload" },
                "health": res.map(|r| text(r.get("resourceHealth"))).unwrap_or_default(),
                "certs": certs.len(), "certsBad": certs.iter().filter(|c| cert_days(c).is_some_and(|x| x <= ctx.cert_warn_days as i64)).count(),
                "pws": pws.len(), "pwsBad": pws.iter().filter(|p| pw_days(p).is_some_and(|x| x <= ctx.password_warn_days as i64) || text(p.get("status")) == "EXPIRED").count(),
            })
        })
        .collect();
    out.push(sheet("vcfopsDomain", &doms, ctx, |r, v| {
        r.s("Instance", v, "instance");
        r.s("Domain", v, "name");
        r.s("Type", v, "type");
        r.s("Domain ID", v, "id");
        r.s("vCenter", v, "vc");
        r.s("State in VCF Operations", v, "state");
        r.s("Health", v, "health");
        r.i("Certificates", v, "certs");
        r.i("Certificates expired or expiring", v, "certsBad");
        r.i("Password accounts", v, "pws");
        r.i("Passwords expired or expiring", v, "pwsBad");
    }));

    // ---------------- deployed components, management services, versions
    let comps: Vec<Value> = d.components.iter().map(|c| { let mut c = c.clone(); c["_instance"] = json!(m.instance_of_lcm.get(&text(c.get("sddcLcmId"))).cloned().unwrap_or_default()); c["_name"] = json!(component_name(&c)); c }).collect();
    out.push(sheet("vcfopsComponent", &comps, ctx, |r, v| {
        r.t("Scope", scope_name(&text(v.get("scope"))));
        r.s("Instance", v, "_instance");
        r.s("Component", v, "_name");
        r.s("Version", v, "version");
        r.s("Type", v, "componentType");
        r.t("Deployment", deployment_name(&text(v.get("deploymentType"))));
        r.s("Size", v, "size");
        r.s("FQDN", v, "fqdn");
        r.s("Status", v, "_status");
        r.n("Nodes", if v.is_null() { None } else { Some(crate::jsheet::arr(v, "nodes").len() as i64) });
        r.s("vCenter", v, "vcenter.fqdn");
        r.s("VCF Services Runtime", v, "vspCluster.fqdn");
        r.s("Runtime cluster type", v, "vspCluster.type");
        r.s("Import status", v, "importStatus");
        r.ms("Certificate expires", v, "_certExpiry");
        r.n("Certificate days left", ctx.days_to(ms_of(v, "_certExpiry")));
        r.s("Component ID", v, "id");
    }));
    let nodes: Vec<Value> = comps
        .iter()
        .flat_map(|c| {
            crate::jsheet::arr(c, "nodes").into_iter().map(|n| {
                let mut n = n.clone();
                n["_component"] = c["_name"].clone();
                n["_instance"] = json!(m.instance_of_lcm.get(&text(n.get("sddcLcmId"))).cloned().unwrap_or_else(|| text(c.get("_instance"))));
                n
            }).collect::<Vec<_>>()
        })
        .collect();
    out.push(sheet("vcfopsComponentNode", &nodes, ctx, |r, v| {
        r.s("Component", v, "_component");
        r.s("Node", v, "name");
        r.s("Instance", v, "_instance");
        r.s("Node type", v, "nodeType");
        r.s("FQDN", v, "fqdn");
        r.s("IP address", v, "ipAddress");
        r.s("Version", v, "version");
        r.s("Size", v, "size");
        r.s("Status", v, "status");
    }));
    // Management services: what runs on the VCF Services Runtime, with the endpoint VCF
    // Operations knows for it; then registered services that matched no component.
    let mut used = std::collections::HashSet::new();
    let mut svc_rows = Vec::new();
    for c in comps.iter().filter(|c| text(c.get("deploymentType")) == "VSP" || text(c.get("componentType")) == "VSP") {
        let fq = text(c.get("fqdn")).to_lowercase();
        let ct = text(c.get("componentType")).to_lowercase().replace('_', "");
        // The registered endpoint: same address; else the only unused service of that type.
        let by_addr = d.services.iter().enumerate().find(|(_, s)| !fq.is_empty() && text(s.get("address")).to_lowercase() == fq);
        let reg = by_addr.or_else(|| {
            let same: Vec<(usize, &Value)> = d
                .services
                .iter()
                .enumerate()
                .filter(|(i, s)| !used.contains(i) && !ct.is_empty() && text(s.get("type")).to_lowercase().replace(['_', '-'], "") == ct)
                .filter(|(_, s)| !comps.iter().any(|c| !text(c.get("fqdn")).is_empty() && text(c.get("fqdn")).eq_ignore_ascii_case(&text(s.get("address")))))
                .collect();
            if same.len() == 1 { Some(same[0]) } else { None }
        });
        if let Some((i, _)) = reg {
            used.insert(i);
        }
        let s = reg.map(|x| x.1.clone()).unwrap_or(Value::Null);
        svc_rows.push(json!({"scope": scope_name(&text(c.get("scope"))), "instance": c["_instance"], "service": c["_name"], "version": text(c.get("version")), "type": text(c.get("componentType")),
            "status": text(c.get("_status")), "fqdn": text(c.get("fqdn")), "runtime": text(at(c, "vspCluster.fqdn")), "registered": if reg.is_some() { "Yes" } else { "No" },
            "endpoint": endpoint(&s), "certSubject": text(s.get("_certSubject")), "certExpiry": s.get("_certExpiry").cloned().unwrap_or(Value::Null)}));
    }
    for (i, s) in d.services.iter().enumerate() {
        if used.contains(&i) {
            continue;
        }
        svc_rows.push(json!({"scope": "", "instance": "", "service": first(s, &["name", "key"]), "version": text(s.get("version")), "type": text(s.get("type")),
            "status": "", "fqdn": text(s.get("address")), "runtime": "", "registered": "Yes", "endpoint": endpoint(s), "certSubject": text(s.get("_certSubject")), "certExpiry": s.get("_certExpiry").cloned().unwrap_or(Value::Null)}));
    }
    out.push(sheet("vcfopsMgmtService", &svc_rows, ctx, |r, v| {
        r.s("Scope", v, "scope");
        r.s("Instance", v, "instance");
        r.s("Service", v, "service");
        r.s("Version", v, "version");
        r.s("Type", v, "type");
        r.s("Status", v, "status");
        r.s("FQDN", v, "fqdn");
        r.s("VCF Services Runtime", v, "runtime");
        r.s("Registered in VCF Operations", v, "registered");
        r.s("Endpoint", v, "endpoint");
        r.s("Certificate subject", v, "certSubject");
        r.ms("Certificate expires", v, "certExpiry");
        r.n("Certificate days left", ctx.days_to(ms_of(v, "certExpiry")));
    }));
    let rel: Vec<Value> = d
        .releases
        .iter()
        .flat_map(|e| crate::jsheet::arr(e, "components").into_iter().map(|c| json!({"release": text(e.get("version")), "c": c})).collect::<Vec<_>>())
        .collect();
    out.push(sheet_ordered("vcfopsReleaseVersion", &rel, ctx, |r, v| {
        r.s("VCF release", v, "release");
        r.t("Component", { let p = text(at(v, "c.publicName")); if p.is_empty() { component_type_name(&text(at(v, "c.type"))).to_string() } else { p } });
        r.s("Type", v, "c.type");
        r.s("Lifecycle by", v, "c.updatedBy");
        r.s("Versions", v, "c.versions");
    }));

    // ---------------- certificates
    let mut certs: Vec<Value> = d.certificates.clone();
    certs.sort_by_key(|c| (cert_days(c).unwrap_or(i64::MAX), text(c.get("applianceFqdn")).to_lowercase(), text(c.get("issuedToCommonName"))));
    out.push(sheet_ordered("vcfopsCertificate", &certs, ctx, |r, v| {
        let esx = text(v.get("appliance")) == "ESX";
        let fq = text(v.get("applianceFqdn"));
        let (inst, dom) = m.domain.get(&text(v.get("domainId"))).cloned().unwrap_or_default();
        let x = |s: String| if esx { ctx.esx_text(&s, &fq) } else { s };
        r.t("Appliance", first(v, &["displayApplianceType", "appliance"]));
        r.t("Appliance FQDN", if esx { ctx.host(&fq) } else { fq.clone() });
        r.t("Instance", inst);
        r.t("Domain", dom);
        r.s("VCF component", v, "vcfComponent");
        r.t("Endpoint", x(text(v.get("vcfEndpoint"))));
        r.t("Category", first(v, &["categoryDisplayName", "category"]));
        r.s("Purpose", v, "certificateMetadata.certificatePurpose");
        r.s("Chain role", v, "certificateMetadata.certificateChainRole");
        r.t("Issued to (CN)", x(text(v.get("issuedToCommonName"))));
        r.t("Issued to", x(text(v.get("issuedTo"))));
        r.s("Issued by", v, "issuedBy");
        r.t("SAN DNS", x(text(at(v, "subjectAlternativeNames.dns"))));
        r.t("SAN IP", { let s = text(at(v, "subjectAlternativeNames.ip")); if esx { ctx.ip(&s) } else { s } });
        r.s("CA type", v, "type");
        r.t("Status", first(v, &["displayStatus", "status"]));
        r.n("Days to expire", cert_days(v));
        r.ms("Expires", v, "expiryDate");
        r.t("Expiry state", { let d = cert_days(v); match d { None => "", Some(x) if x < 0 => "Expired", Some(x) if x <= ctx.cert_warn_days as i64 => "Expiring", _ => "OK" } });
        r.t("Auto renew", first(v, &["displayAutoRenewState", "autoRenewState"]));
        r.s("Auto renew status", v, "autoRenewInfo.autoRenewStatus");
        r.s("Auto renew failure", v, "autoRenewInfo.autoRenewFailureReason");
        r.s("Management level", v, "certificateMetadata.managementLevel");
    }));
    out.push(sheet("vcfopsCertAuthority", &d.cas, ctx, |r, v| {
        r.s("Type", v, "type");
        r.s("Server URL", v, "serverUrl");
        r.s("Template", v, "templateName");
        r.s("Authentication", v, "authMode");
        r.s("Client certificate CN", v, "clientCn");
        r.ms("Client certificate expires", v, "clientExpiry");
        r.s("Client certificate thumbprint", v, "clientThumbprint");
        r.s("Common name", v, "commonName");
        r.s("Organization", v, "organization");
        r.s("Organization unit", v, "organizationUnit");
        r.s("Locality", v, "locality");
        r.s("State", v, "state");
        r.s("Country", v, "country");
    }));

    // ---------------- passwords (state only)
    let mut pws: Vec<Value> = d.passwords.clone();
    pws.sort_by_key(|p| (pw_days(p).unwrap_or(i64::MAX), text(p.get("applianceFqdn")).to_lowercase(), text(p.get("userName"))));
    out.push(sheet_ordered("vcfopsPassword", &pws, ctx, |r, v| {
        let esx = text(v.get("appliance")) == "ESX";
        let fq = text(v.get("applianceFqdn"));
        let (inst, dom) = m.domain.get(&text(v.get("vcfDomainId"))).cloned().unwrap_or_default();
        r.t("Appliance", first(v, &["displayApplianceType", "appliance"]));
        r.t("Appliance FQDN", if esx { ctx.host(&fq) } else { fq.clone() });
        r.t("Instance", inst);
        r.t("Domain", dom);
        r.s("User", v, "userName");
        r.s("Account type", v, "accountType");
        r.s("Credential type", v, "credentialType");
        r.t("Alias", { let a = text(v.get("passwordAlias")); if esx { ctx.esx_text(&a, &fq) } else { a } });
        r.t("Managed by", { let s = text(v.get("managedByFqdn")); if esx && s.eq_ignore_ascii_case(&fq) { ctx.host(&s) } else { s } });
        r.s("Cluster account", v, "clusterInfo.accountType");
        r.s("Status", v, "status");
        r.ms("Last changed", v, "lastPasswordUpdateTimestamp");
        r.n("Password age (days)", ms_of(v, "lastPasswordUpdateTimestamp").map(|x| ((ctx.now_ms - x) / DAY_MS).max(0)));
        r.ms("Expires", v, "expiryDate");
        r.n("Days to expire", pw_days(v));
        r.t("Expiry state", { let st = text(v.get("status")); if st == "EXPIRED" { "Expired" } else { expiry_state(ctx, ms_of(v, "expiryDate"), ctx.password_warn_days) } });
    }));
    out.push(sheet("vcfopsPasswordPolicy", &d.policies, ctx, |r, v| {
        r.s("Policy", v, "name");
        r.t("Fleet-wide", yes_no(boolean(v.get("fleet"))));
        r.i("Minimum length", v, "complexityConstraints.minLength");
        r.i("Minimum lowercase", v, "complexityConstraints.minLowercase");
        r.i("Minimum uppercase", v, "complexityConstraints.minUppercase");
        r.i("Minimum numeric", v, "complexityConstraints.minNumeric");
        r.i("Minimum special", v, "complexityConstraints.minSpecial");
        r.i("Password history", v, "complexityConstraints.passwordHistory");
        r.n("Expiration (days)", int(at(v, "expirationConstraints.passwordExpirationDays")).or_else(|| int(at(v, "expirationConstraints.maxDays"))));
        r.i("Warning (days)", v, "expirationConstraints.warnDays");
        r.i("Lockout after failures", v, "lockoutConstraints.lockoutMaxAuthFailures");
        r.i("Lockout period (s)", v, "lockoutConstraints.lockoutPeriod");
        r.i("Failure interval (s)", v, "lockoutConstraints.lockoutEvaluationPeriod");
        r.ms("Created", v, "createdAt");
        r.ms("Updated", v, "updatedAt");
        r.s("Policy ID", v, "id");
    }));
    out.push(sheet("vcfopsPolicyCompliance", &d.groups, ctx, |r, v| {
        r.t("Level", scope_name(&text(v.get("componentGroup"))));
        r.s("Component group", v, "componentGroupResourceName");
        r.s("FQDN", v, "componentGroupResourceFqdn");
        r.s("Policy", v, "policyName");
        r.s("Compliance", v, "componentGroupComplianceStatus");
        r.ms("Checked", v, "complianceUpdatedAt");
        r.s("Last task", v, "taskType");
    }));
    out.push(sheet("vcfopsPolicyComponent", &d.group_components, ctx, |r, v| {
        let esx = is_esx_type(&text(v.get("componentResourceType")));
        let fq = text(v.get("componentResourceFqdn"));
        r.s("Component", v, "componentDisplayName");
        r.t("Resource", { let n = text(v.get("componentResourceName")); if esx { ctx.esx_text(&n, &fq).replace(&fq, &ctx.host(&fq)) } else { n } });
        r.t("FQDN", if esx { ctx.host(&fq) } else { fq.clone() });
        r.s("Resource type", v, "componentResourceType");
        r.s("Compliance", v, "componentComplianceStatus");
        r.ms("Checked", v, "complianceUpdatedAt");
        r.t("Clustered", yes_no(boolean(v.get("isClustered"))));
        r.s("Current constraints", v, "snapshot.current");
        r.s("Desired constraints", v, "snapshot.desired");
    }));

    // ---------------- inventory of the VCF integration
    let is_host = |r: &Value| { let k = text(r.pointer("/resourceKey/resourceKindKey")).to_lowercase(); k.contains("host") && !k.contains("vcenter") && !k.contains("cluster") };
    out.push(sheet("vcfopsInventory", &d.inventory, ctx, |r, v| {
        let name = text(v.pointer("/resourceKey/name"));
        r.s("Resource kind", v, "resourceKey.resourceKindKey");
        r.t("Name", if is_host(v) { ctx.host(&name) } else { name.clone() });
        r.s("Health", v, "resourceHealth");
        r.f("Health score", crate::jsheet::num(v.get("resourceHealthValue")));
        r.t("State", crate::jsheet::join(v, "resourceStatusStates", |s| text(s.get("resourceState"))));
        r.t("Collection status", crate::jsheet::join(v, "resourceStatusStates", |s| text(s.get("resourceStatus"))));
        r.t("VCF integration", crate::jsheet::join(v, "resourceStatusStates", |s| m.adapter.get(&text(s.get("adapterInstanceId"))).cloned().unwrap_or_default()));
        r.t("Identifiers", {
            let s = crate::jsheet::join(v, "resourceKey.resourceIdentifiers", |i| { let val = text(i.get("value")); if val.is_empty() { String::new() } else { format!("{}={val}", text(i.pointer("/identifierType/name"))) } });
            if is_host(v) { ctx.esx_text(&s, &name) } else { s }
        });
        r.s("Adapter kind", v, "resourceKey.adapterKindKey");
        r.ms("Created", v, "creationTime");
    }));
    let props: Vec<Value> = d
        .inventory
        .iter()
        .flat_map(|res| {
            let name = text(res.pointer("/resourceKey/name"));
            let host = is_host(res);
            let kind = text(res.pointer("/resourceKey/resourceKindKey"));
            crate::jsheet::arr(res, "_props").into_iter().map(move |p| {
                let val = text(p.get("value"));
                json!({"kind": kind, "res": if host { ctx.host(&name) } else { name.clone() }, "name": text(p.get("name")), "value": if host { ctx.esx_text(&val, &name) } else { val }})
            }).collect::<Vec<_>>()
        })
        .collect();
    out.push(sheet("vcfopsProperty", &props, ctx, |r, v| {
        r.s("Resource kind", v, "kind");
        r.s("Resource", v, "res");
        r.s("Property", v, "name");
        r.s("Value", v, "value");
    }));

    // ---------------- health and metadata
    let h = health(d, &m, &comps, ctx);
    out.push(sheet("vcfopsHealth", &h, ctx, |r, v| {
        r.s("Name", v, "name");
        r.s("Kind", v, "kind");
        r.s("Instance", v, "instance");
        r.s("Message", v, "message");
    }));
    let meta = json!({"version": ctx.version, "collector": env!("CARGO_PKG_VERSION"), "zone": crate::util::zone_label(), "anon": ctx.anon.is_some(), "certDays": ctx.cert_warn_days, "pwDays": ctx.password_warn_days});
    out.push(sheet("vcfopsMetaData", &[meta], ctx, |r, v| {
        r.s("VCF Operations version", v, "version");
        r.s("VEAT-Collector version", v, "collector");
        r.put("xlsx creation datetime", true, if v.is_null() { Cell::E } else { Cell::D(crate::util::now_local()) });
        r.s("Time zone", v, "zone");
        r.b("Anonymized", v, "anon");
        r.i("Certificate warning (days)", v, "certDays");
        r.i("Password warning (days)", v, "pwDays");
    }));
    out
}

/// A resource type that is an ESX host.
fn is_esx_type(t: &str) -> bool {
    let l = t.to_lowercase();
    l == "esx" || l == "hostsystem" || l == "esx_host"
}

fn endpoint(s: &Value) -> String {
    let addr = text(s.get("address"));
    if addr.is_empty() {
        return String::new();
    }
    let port = text(s.get("port"));
    let bp = text(s.get("basePath"));
    format!("{addr}{}{bp}", if port.is_empty() || port == "443" { String::new() } else { format!(":{port}") })
}

/// vcfopsHealth: things worth a look, one row each.
fn health(d: &Data, m: &Map, comps: &[Value], ctx: &Ctx) -> Vec<Value> {
    let mut h = Vec::new();
    let mut add = |name: String, kind: &str, instance: String, msg: String| h.push(json!({"name": name, "kind": kind, "instance": instance, "message": msg}));
    let st = text(d.node_status.get("status"));
    if !st.is_empty() && st != "ONLINE" {
        add(ctx.server.clone(), "VCF Operations", String::new(), format!("node status {st} {}", text(d.node_status.get("details"))).trim().to_string());
    }
    for s in &d.node_services {
        let hs = text(s.get("health"));
        if !hs.is_empty() && hs != "OK" {
            add(text(s.get("name")), "VCF Operations service", String::new(), format!("health {hs} {}", text(s.get("details"))).trim().to_string());
        }
    }
    if boolean(at(&d.fleet, "health.up")) == Some(false) {
        add(text(d.fleet.get("address")), "Fleet Lifecycle", String::new(), "Fleet Lifecycle reports it is down".into());
    }
    for i in &m.instances {
        let l = i.get("lcm").unwrap_or(&Value::Null);
        let s = text(l.get("status"));
        if !s.is_empty() && s != "HEALTHY" {
            add(text(l.get("fqdn")), "SDDC Lifecycle", text(i.get("name")), format!("status {s}"));
        }
        if at(l, "backupConfig").is_some() && boolean(at(l, "backupConfig.fullSchedule.enabled")) != Some(true) {
            add(text(i.get("name")), "VCF instance", text(i.get("name")), "no scheduled full backup of the management components".into());
        }
        let a = i.get("adapter").unwrap_or(&Value::Null);
        if let Some(lc) = ms_of(a, "lastCollected")
            && ctx.now_ms - lc > DAY_MS
        {
            add(text(a.pointer("/resourceKey/name")), "VCF integration", text(i.get("name")), format!("last collection {} days ago", (ctx.now_ms - lc) / DAY_MS));
        }
        for (k, what) in [("_groupCertExpiry", "SDDC group certificate"), ("_depotCertExpiry", "Software depot certificate")] {
            match expiry_state(ctx, ms_of(l, k), ctx.cert_warn_days) {
                "Expired" => add(text(i.get("name")), what, text(i.get("name")), "certificate expired".into()),
                "Expiring" => add(text(i.get("name")), what, text(i.get("name")), format!("certificate expires in {} days", ctx.days_to(ms_of(l, k)).unwrap_or(0))),
                _ => {}
            }
        }
    }
    for dm in &d.domains {
        let s = text(dm.get("state"));
        if s != "Configured" {
            let (inst, name) = m.domain.get(&text(dm.get("domainId"))).cloned().unwrap_or_default();
            add(if name.is_empty() { text(dm.get("domainId")) } else { name }, "Domain", inst, format!("{} in VCF Operations ({})", s.to_lowercase(), host_of(&text(dm.get("vcUrl")))));
        }
    }
    for c in comps {
        let s = text(c.get("_status"));
        if !s.is_empty() && s != "Running" {
            add(text(c.get("_name")), "Component", text(c.get("_instance")), format!("status {s}"));
        }
        if text(c.get("importStatus")) == "IMPORT_FAILED" {
            add(text(c.get("_name")), "Component", text(c.get("_instance")), "import failed".into());
        }
        match expiry_state(ctx, ms_of(c, "_certExpiry"), ctx.cert_warn_days) {
            "Expired" => add(text(c.get("_name")), "Component certificate", text(c.get("_instance")), "certificate expired".into()),
            "Expiring" => add(text(c.get("_name")), "Component certificate", text(c.get("_instance")), format!("certificate expires in {} days", ctx.days_to(ms_of(c, "_certExpiry")).unwrap_or(0))),
            _ => {}
        }
        for n in crate::jsheet::arr(c, "nodes") {
            let ns = text(n.get("status"));
            if !ns.is_empty() && !["running", "healthy", "ok", "ready", "active"].contains(&ns.to_lowercase().as_str()) {
                add(first(n, &["name", "fqdn"]), "Component node", text(c.get("_instance")), format!("{}: status {ns}", text(c.get("_name"))));
            }
        }
    }
    for s in &d.services {
        match expiry_state(ctx, ms_of(s, "_certExpiry"), ctx.cert_warn_days) {
            "Expired" => add(first(s, &["name", "key"]), "Management service certificate", String::new(), "certificate expired".into()),
            "Expiring" => add(first(s, &["name", "key"]), "Management service certificate", String::new(), format!("certificate expires in {} days", ctx.days_to(ms_of(s, "_certExpiry")).unwrap_or(0))),
            _ => {}
        }
    }
    for c in &d.certificates {
        let esx = text(c.get("appliance")) == "ESX";
        let fq = text(c.get("applianceFqdn"));
        let fq_shown = if esx { ctx.host(&fq) } else { fq.clone() };
        let cn = text(c.get("issuedToCommonName"));
        let cn = if esx { ctx.esx_text(&cn, &fq) } else { cn };
        let inst = m.domain.get(&text(c.get("domainId"))).map(|x| x.0.clone()).unwrap_or_default();
        let days = int(c.get("daysToExpire")).or_else(|| ctx.days_to(ms_of(c, "expiryDate")));
        let cat = first(c, &["categoryDisplayName", "category"]);
        let cat = if cat.to_lowercase().contains("cert") { cat } else { format!("{cat} certificate").trim().to_string() };
        let what = format!("{cat} {cn}").trim().to_string();
        match days {
            Some(x) if x < 0 => add(fq_shown.clone(), "Certificate", inst.clone(), format!("{what} expired {} days ago", -x)),
            Some(x) if x <= ctx.cert_warn_days as i64 => add(fq_shown.clone(), "Certificate", inst.clone(), format!("{what} expires in {x} days")),
            _ => {}
        }
        let f = text(at(c, "autoRenewInfo.autoRenewFailureReason"));
        if !f.is_empty() {
            add(fq_shown, "Certificate", inst, format!("{what}: auto renew failed: {f}"));
        }
    }
    for p in &d.passwords {
        let esx = text(p.get("appliance")) == "ESX";
        let fq = text(p.get("applianceFqdn"));
        let fq_shown = if esx { ctx.host(&fq) } else { fq };
        let inst = m.domain.get(&text(p.get("vcfDomainId"))).map(|x| x.0.clone()).unwrap_or_default();
        let user = text(p.get("userName"));
        match (ctx.days_to(ms_of(p, "expiryDate")), text(p.get("status")).as_str()) {
            (Some(x), _) if x < 0 => add(fq_shown, "Password", inst, format!("password of {user} expired {} days ago", -x)),
            (_, "EXPIRED") => add(fq_shown, "Password", inst, format!("password of {user} expired")),
            (Some(x), _) if x <= ctx.password_warn_days as i64 => add(fq_shown, "Password", inst, format!("password of {user} expires in {x} days")),
            _ => {}
        }
    }
    for g in &d.groups {
        let s = text(g.get("componentGroupComplianceStatus"));
        if ["NON_COMPLIANT", "FAILED"].contains(&s.as_str()) {
            add(text(g.get("componentGroupResourceName")), "Password policy", String::new(), format!("{} with policy {}", s.to_lowercase().replace('_', "-"), text(g.get("policyName"))));
        }
    }
    for c in &d.group_components {
        let s = text(c.get("componentComplianceStatus"));
        if ["NON_COMPLIANT", "FAILED"].contains(&s.as_str()) {
            let name = first(c, &["componentResourceFqdn", "componentResourceName"]);
            let name = if is_esx_type(&text(c.get("componentResourceType"))) { ctx.host(&name) } else { name };
            add(name, "Password policy", String::new(), format!("{}: {}", text(c.get("componentDisplayName")), s.to_lowercase().replace('_', "-")));
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_and_layout() {
        assert_eq!(host_of("https://vc01.example.local/sdk"), "vc01.example.local");
        assert_eq!(host_of("https://VC01.example.local:443"), "vc01.example.local");
        assert_eq!(host_of("vc02.example.local"), "vc02.example.local");
        assert_eq!(host_of("https://[fd00::1]:8443/x"), "fd00::1");
        let l = layout();
        assert!(l.iter().all(|(_, h)| h.last().map(String::as_str) == Some("VCF Operations")));
        assert!(l.iter().any(|(n, _)| *n == "vcfopsCertificate") && l.iter().any(|(n, _)| *n == "vcfopsPassword"));
    }

    #[test]
    fn headers_match_rows_and_states() {
        let mut d = Data::default();
        let now = 1_800_000_000_000i64;
        d.certificates = vec![
            json!({"appliance": "ESX", "applianceFqdn": "esx01.example.local", "issuedToCommonName": "esx01.example.local", "expiryDate": now - 5 * DAY_MS, "domainId": "d1", "subjectAlternativeNames": {"dns": ["esx01.example.local"], "ip": ["10.0.0.11"]}}),
            json!({"appliance": "VCENTER", "applianceFqdn": "vc01.example.local", "daysToExpire": 10, "domainId": "d1"}),
            json!({"appliance": "SDDC_MANAGER", "applianceFqdn": "sddc01.example.local", "daysToExpire": 400}),
        ];
        d.passwords = vec![json!({"appliance": "ESX", "applianceFqdn": "esx01.example.local", "userName": "root", "expiryDate": now + 3 * DAY_MS, "vcfDomainId": "d1"}), json!({"appliance": "VCENTER", "applianceFqdn": "vc01.example.local", "userName": "root", "status": "EXPIRED"})];
        d.domains = vec![json!({"integration": "a1", "integrationName": "vcf-01", "domainId": "d1", "vcUrl": "https://vc01.example.local", "state": "Configured"})];
        d.adapters = vec![json!({"id": "a1", "resourceKey": {"name": "vcf-01"}})];
        let anon = crate::anon::Anon::new(b"0123456789abcdef0123456789abcdef", false);
        let ctx = Ctx { anon: Some(&anon), server: "ops:443".into(), version: "9.1.0.0".into(), cert_warn_days: 30, password_warn_days: 14, now_ms: now };
        let b = build(&d, &ctx);
        for s in &b {
            for r in &s.rows {
                assert_eq!(r.len(), s.headers.len(), "{}", s.name);
            }
        }
        let sheet = |n: &str| b.iter().find(|s| s.name == n).unwrap();
        let col = |s: &Built, h: &str| s.headers.iter().position(|x| x == h).unwrap();
        let c = sheet("vcfopsCertificate");
        assert_eq!(c.rows[0][col(c, "Expiry state")].to_csv(), "Expired");
        assert!(c.rows[0][col(c, "Appliance FQDN")].to_csv().starts_with("esx-"), "ESX name anonymized");
        assert!(!c.rows[0][col(c, "SAN DNS")].to_csv().contains("esx01"));
        assert!(!c.rows[0][col(c, "SAN IP")].to_csv().contains("10.0.0.11"));
        assert_eq!(c.rows[0][col(c, "Instance")].to_csv(), "vcf-01");
        assert_eq!(c.rows[1][col(c, "Expiry state")].to_csv(), "Expiring");
        assert_eq!(c.rows[2][col(c, "Expiry state")].to_csv(), "OK");
        assert_eq!(c.rows[1][col(c, "Appliance FQDN")].to_csv(), "vc01.example.local", "appliances kept");
        let p = sheet("vcfopsPassword");
        assert_eq!(p.rows[0][col(p, "Expiry state")].to_csv(), "Expiring");
        assert_eq!(p.rows[1][col(p, "Expiry state")].to_csv(), "Expired");
        let h = sheet("vcfopsHealth");
        assert_eq!(h.rows.len(), 4, "expired + expiring certificate, expiring + expired password");
        let dm = sheet("vcfopsDomain");
        assert_eq!(dm.rows[0][col(dm, "Certificates expired or expiring")].to_csv(), "2");
    }
}
