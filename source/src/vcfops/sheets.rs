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
    /// domain id (the SDDC Manager's, and the VCF integration's) -> (instance, domain name)
    domain: HashMap<String, (String, String)>,
    /// adapter instance id -> name
    adapter: HashMap<String, String>,
    /// one row per instance
    instances: Vec<Value>,
    /// one row per domain
    domains: Vec<Value>,
}

/// Value of a resource identifier (`resourceKey.resourceIdentifiers`), by name.
pub fn ident(r: &Value, name: &str) -> String {
    r.pointer("/resourceKey/resourceIdentifiers")
        .and_then(|x| x.as_array())
        .and_then(|ids| ids.iter().find(|i| text(i.pointer("/identifierType/name")).eq_ignore_ascii_case(name)))
        .map(|i| text(i.get("value")))
        .unwrap_or_default()
}

/// Resource kind and adapter kind of an inventory resource or adapter instance.
pub fn kind_of(r: &Value) -> String {
    text(r.pointer("/resourceKey/resourceKindKey"))
}
pub fn adapter_kind_of(r: &Value) -> String {
    text(r.pointer("/resourceKey/adapterKindKey"))
}

/// A property of an inventory resource (`_props`), by name.
pub fn prop(r: &Value, name: &str) -> String {
    r.get("_props").and_then(|x| x.as_array()).and_then(|ps| ps.iter().find(|p| text(p.get("name")).eq_ignore_ascii_case(name))).map(|p| text(p.get("value"))).unwrap_or_default()
}

/// Collection status of a resource ("DATA_RECEIVING" -> "Data receiving").
fn collection_status(r: &Value) -> String {
    pretty(&r.pointer("/resourceStatusStates/0/resourceStatus").map(|x| text(Some(x))).unwrap_or_default())
}

fn health_of(r: Option<&Value>) -> String {
    r.map(|r| text(r.get("resourceHealth"))).unwrap_or_default()
}

fn inventory_of<'d>(d: &'d Data, kind: &str) -> impl Iterator<Item = &'d Value> + 'd {
    let k = kind.to_string();
    d.inventory.iter().filter(move |r| kind_of(r).eq_ignore_ascii_case(&k))
}

/// SDDC Manager of a VCF integration (adapter instance or its integration answer).
fn sddc_of_integration(a: &Value) -> String {
    let h = ident(a, "SDDCManager_Hostname");
    if !h.is_empty() {
        return h.to_lowercase();
    }
    a.pointer("/_integration/resourceIdentifiers")
        .and_then(|x| x.as_array())
        .and_then(|ids| ids.iter().find(|i| text(i.get("name")).eq_ignore_ascii_case("SDDCManager_Hostname")))
        .map(|i| text(i.get("value")).to_lowercase())
        .unwrap_or_default()
}

/// Management vCenter of each SDDC Manager, from the VCF integration's domains.
fn mgmt_vc_of(d: &Data) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for r in inventory_of(d, "VCFDomain") {
        if ident(r, "Type").eq_ignore_ascii_case("MANAGEMENT") {
            m.insert(ident(r, "SDDCManager_Hostname").to_lowercase(), host_of(&ident(r, "VcUrl")));
        }
    }
    m
}

/// SDDC Manager each SDDC lifecycle service belongs to (by its management vCenter), else its own FQDN.
fn lcm_key(d: &Data, l: &Value, mgmt: &HashMap<String, String>) -> String {
    let vc = text(l.pointer("/vcenter/fqdn")).to_lowercase();
    if let Some((sddc, _)) = mgmt.iter().find(|(_, v)| !vc.is_empty() && **v == vc) {
        return sddc.clone();
    }
    // a VCF integration whose domains name that vCenter
    if let Some(dm) = d.domains.iter().find(|x| !vc.is_empty() && host_of(&text(x.get("vcUrl"))) == vc)
        && let Some(a) = d.adapters.iter().find(|a| text(a.get("id")) == text(dm.get("integration")))
    {
        let s = sddc_of_integration(a);
        if !s.is_empty() {
            return s;
        }
    }
    text(l.get("fqdn")).to_lowercase()
}

/// One key per VCF instance (its SDDC Manager), from every source that knows instances.
pub fn instance_keys(d: &Data) -> Vec<String> {
    let mgmt = mgmt_vc_of(d);
    let mut keys = std::collections::BTreeSet::new();
    for a in &d.adapters {
        let s = sddc_of_integration(a);
        keys.insert(if s.is_empty() { text(a.pointer("/resourceKey/name")).to_lowercase() } else { s });
    }
    for r in inventory_of(d, "VCF_DEPLOYMENT") {
        let u = ident(r, "VCF_DEPLOYMENT_URL");
        let u = if u.is_empty() { text(r.pointer("/resourceKey/name")) } else { u };
        keys.insert(host_of(&u));
    }
    for l in &d.sddc_lcms {
        keys.insert(lcm_key(d, l, &mgmt));
    }
    keys.retain(|k| !k.is_empty());
    keys.into_iter().collect()
}

/// Infrastructure Health applications: resource kind -> component.
const APPS: &[(&str, &str)] = &[
    ("SDDC_MANAGER_APP", "SDDC Manager"),
    ("VC_APP", "vCenter"),
    ("NSX_T_APP", "NSX Manager"),
    ("VSAN_APP", "vSAN"),
    ("ARIA_OPS_APP", "VCF Operations"),
    ("ARIA_LOGS_APP", "VCF Operations for logs"),
    ("ARIA_NETWORKS_APP", "VCF Operations for networks"),
    ("ARIA_AUTO_APP", "VCF Automation"),
    ("ARIA_LIFECYCLE_APP", "VCF Operations fleet management"),
    ("VIDM_APP", "Workspace ONE Access"),
    ("SRM_APP", "VCF Protection and Recovery"),
    ("VRO_APP", "VCF Automation Orchestrator"),
];

/// Registered service type -> (component, scope).
fn service_component(t: &str) -> Option<(&'static str, &'static str)> {
    Some(match t {
        "VCF_FLEET_LCM" => ("Fleet Lifecycle", "Fleet"),
        "VCF_FDS" => ("Software Depot", "Fleet"),
        "VCF_SALT_RAAS" => ("Salt RaaS", "Fleet"),
        "VCF_OPS_LI" => ("VCF Operations for logs", "Fleet"),
        "VCF_OPS_NI" => ("VCF Operations for networks", "Fleet"),
        "VCFA" => ("VCF Automation", "Fleet"),
        "VCF_VODAP" => ("Real-time Metrics", "Instance"),
        "VCF_VSP" => ("VCF Services Runtime", "Instance"),
        "VCF_VSP_IS" => ("VCF Services Runtime identity service", "Instance"),
        _ => return None,
    })
}

/// The address an Infrastructure Health application names (first *_URL, *_HOST or *_SERVER identifier).
fn app_host(r: &Value) -> String {
    r.pointer("/resourceKey/resourceIdentifiers")
        .and_then(|x| x.as_array())
        .and_then(|ids| {
            ids.iter().find(|i| {
                let n = text(i.pointer("/identifierType/name")).to_uppercase();
                (n.ends_with("_URL") || n.ends_with("_HOST") || n.ends_with("_SERVER")) && !text(i.get("value")).is_empty()
            })
        })
        .map(|i| host_of(&text(i.get("value"))))
        .unwrap_or_default()
}

/// A version among a resource's properties: the usual names first, then any property whose
/// last part is "version".
pub fn version_prop(r: &Value) -> String {
    for n in ["APPLICATION|VERSION", "summary|version_4d", "summary|version", "summary|productVersion", "config|version", "version", "Version", "summary|build", "about|version"] {
        let v = prop(r, n);
        if !v.is_empty() {
            return v;
        }
    }
    r.get("_props")
        .and_then(|x| x.as_array())
        .and_then(|ps| {
            ps.iter().find(|p| {
                let n = text(p.get("name")).to_lowercase();
                let last = n.rsplit('|').next().unwrap_or("");
                (last == "version" || last == "productversion" || last == "fullversion") && !text(p.get("value")).is_empty()
            })
        })
        .map(|p| text(p.get("value")))
        .unwrap_or_default()
}

fn domain_type(t: &str) -> &str {
    match t.to_uppercase().as_str() {
        "MANAGEMENT" => "Management",
        "VI" | "WORKLOAD" | "VI_DOMAIN" => "Workload",
        _ => t,
    }
}

fn build_map(d: &Data) -> Map {
    let adapter: HashMap<String, String> = d.monitored.iter().chain(d.adapters.iter()).map(|a| (text(a.get("id")), text(a.pointer("/resourceKey/name")))).collect();
    let mgmt = mgmt_vc_of(d);
    let mut instances = Vec::new();
    let mut instance_of_lcm = HashMap::new();
    let mut name_of: HashMap<String, String> = HashMap::new();
    for k in instance_keys(d) {
        let a = d.adapters.iter().find(|a| sddc_of_integration(a) == k || (sddc_of_integration(a).is_empty() && text(a.pointer("/resourceKey/name")).eq_ignore_ascii_case(&k)));
        let ai = a.and_then(|a| inventory_of(d, "VcfAdapterInstance").find(|r| ident(r, "SDDCManager_Hostname").eq_ignore_ascii_case(&k) || text(r.pointer("/resourceKey/name")) == text(a.pointer("/resourceKey/name"))));
        let dep = inventory_of(d, "VCF_DEPLOYMENT").find(|r| host_of(&ident(r, "VCF_DEPLOYMENT_URL")) == k || host_of(&text(r.pointer("/resourceKey/name"))) == k);
        let sddc_app = inventory_of(d, "SDDC_MANAGER_APP").find(|r| host_of(&ident(r, "SDDC_MANAGER_APP_URL")) == k);
        let lcm = d.sddc_lcms.iter().find(|l| lcm_key(d, l, &mgmt) == k);
        let uuid = a.map(|a| ident(a, "SDDCManager_uuid")).filter(|s| !s.is_empty()).or_else(|| ai.map(|r| ident(r, "SDDCManager_uuid"))).unwrap_or_default();
        // VCF Services Runtime clusters of this instance (Management Services adapter instances)
        let runtimes: Vec<String> = d
            .monitored
            .iter()
            .filter(|m| adapter_kind_of(m).eq_ignore_ascii_case("VMSP") && !uuid.is_empty() && ident(m, "VCF_UUID").eq_ignore_ascii_case(&uuid))
            .map(|m| {
                let h = first(m, &["resourceKey.name"]);
                let t = ident(m, "CLUSTER_TYPE");
                if t.is_empty() { h } else { format!("{h} ({})", t.to_lowercase()) }
            })
            .collect();
        let name = lcm.map(|l| first(l, &["sddcGroupName"])).filter(|s| !s.is_empty()).or_else(|| a.map(|a| text(a.pointer("/resourceKey/name")))).unwrap_or_else(|| k.clone());
        let vc = mgmt.get(&k).cloned().or_else(|| lcm.map(|l| text(l.pointer("/vcenter/fqdn")).to_lowercase())).unwrap_or_default();
        if let Some(l) = lcm {
            instance_of_lcm.insert(text(l.get("id")), name.clone());
        }
        name_of.insert(k.clone(), name.clone());
        let sddc_version = sddc_app.map(version_prop).unwrap_or_default();
        instances.push(json!({"name": name, "sddc": k, "uuid": uuid, "sddcVersion": sddc_version, "lcm": lcm, "adapter": a, "adapterRes": ai, "deployment": dep, "sddcApp": sddc_app, "mgmtVc": vc, "runtimes": runtimes.join(", ")}));
    }
    // Domains: as the VCF integration reports them (VCFDomain resources), with the state VCF
    // Operations gives them and their health; then domains only one of those sources knows.
    let mut domains = Vec::new();
    let mut domain = HashMap::new();
    let mut used_api = std::collections::HashSet::new();
    for r in inventory_of(d, "VCFDomain") {
        let sddc = ident(r, "SDDCManager_Hostname").to_lowercase();
        let id = ident(r, "VcfDomainId");
        let vc = host_of(&ident(r, "VcUrl"));
        let api = d.domains.iter().enumerate().find(|(_, x)| !vc.is_empty() && host_of(&text(x.get("vcUrl"))) == vc && d.adapters.iter().any(|a| text(a.get("id")) == text(x.get("integration")) && (sddc_of_integration(a) == sddc || sddc.is_empty())));
        if let Some((i, _)) = api {
            used_api.insert(i);
        }
        let ih = inventory_of(d, "VCF_DOMAIN").find(|x| !id.is_empty() && ident(x, "VCF_DOMAIN_ID") == id);
        let inst = name_of.get(&sddc).cloned().unwrap_or_else(|| sddc.clone());
        let name = text(r.pointer("/resourceKey/name"));
        let api_id = api.map(|(_, x)| text(x.get("domainId"))).unwrap_or_default();
        for i in [&id, &api_id] {
            if !i.is_empty() {
                domain.insert(i.clone(), (inst.clone(), name.clone()));
            }
        }
        let t = ident(r, "Type");
        let t = if t.is_empty() { prop(r, "configuration|DomainType") } else { t };
        domains.push(json!({"instance": inst, "name": name, "id": id, "ids": [id, api_id], "type": domain_type(&t), "vc": vc, "nsx": host_of(&ident(r, "NsxUrl")),
            "state": api.map(|(_, x)| text(x.get("state"))).unwrap_or_default(), "health": health_of(ih.or(Some(r))), "collection": collection_status(r),
            "vcfState": prop(r, "configuration|DomainState"), "vcVersion": prop(r, "configuration|VCVersion"), "nsxVersion": prop(r, "configuration|NSXVersion"),
            "datastore": prop(r, "configuration|PrimaryDatastoreType"), "sso": prop(r, "configuration|IsManagementSsoDomain")}));
    }
    for (i, x) in d.domains.iter().enumerate() {
        if used_api.contains(&i) {
            continue;
        }
        let a = d.adapters.iter().find(|a| text(a.get("id")) == text(x.get("integration")));
        let sddc = a.map(sddc_of_integration).unwrap_or_default();
        let inst = name_of.get(&sddc).cloned().unwrap_or_else(|| text(x.get("integrationName")));
        let id = text(x.get("domainId"));
        let vc = host_of(&text(x.get("vcUrl")));
        domain.insert(id.clone(), (inst.clone(), String::new()));
        domains.push(json!({"instance": inst, "name": "", "id": id, "ids": [id], "type": if !vc.is_empty() && mgmt.get(&sddc) == Some(&vc) { "Management" } else { "" }, "vc": vc, "nsx": "",
            "state": text(x.get("state")), "health": "", "collection": ""}));
    }
    if domains.is_empty() {
        for r in inventory_of(d, "VCF_DOMAIN") {
            let id = ident(r, "VCF_DOMAIN_ID");
            let name = text(r.pointer("/resourceKey/name"));
            domain.insert(id.clone(), (String::new(), name.clone()));
            domains.push(json!({"instance": "", "name": name, "id": id, "ids": [id], "type": "", "vc": "", "nsx": "", "state": "", "health": health_of(Some(r)), "collection": collection_status(r)}));
        }
    }
    Map { instance_of_lcm, domain, adapter, instances, domains }
}

/// Sheet names and headers (`layout --source vcfops`).
pub fn layout() -> Vec<(&'static str, Vec<String>)> {
    layout_built().into_iter().map(|b| (b.name, b.headers)).collect()
}

/// Every sheet with no rows (headers and column kinds).
pub fn layout_built() -> Vec<Built> {
    let ctx = Ctx { anon: None, server: String::new(), version: String::new(), cert_warn_days: 30, password_warn_days: 14, now_ms: 0 };
    build(&Data::default(), &ctx)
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

    let comps: Vec<Value> = d.components.iter().map(|c| { let mut c = c.clone(); c["_instance"] = json!(m.instance_of_lcm.get(&text(c.get("sddcLcmId"))).cloned().unwrap_or_default()); c["_name"] = json!(component_name(&c)); c["_source"] = json!("Fleet Lifecycle"); c }).collect();
    let svc_rows = mgmt_services(d, &m, &comps);
    let mut all_comps = ops_components(d, &m, &comps, ctx);
    let nodes = component_nodes(d, &m, &comps, ctx);
    // nodes per component: Fleet Lifecycle's own list, else the nodes VCF Operations knows for it
    for c in all_comps.iter_mut() {
        let n = if c.get("nodes").is_some() {
            Some(crate::jsheet::arr(c, "nodes").len())
        } else {
            let (name, fq) = (text(c.get("_name")), text(c.get("fqdn")));
            Some(nodes.iter().filter(|x| !fq.is_empty() && text(x.get("_component")) == name && text(x.get("_compFqdn")).eq_ignore_ascii_case(&fq)).count()).filter(|n| *n > 0)
        };
        c["_nodes"] = json!(n);
    }
    let comp_scope = |s: &str| all_comps.iter().filter(|c| text(c.get("scope")) == s && text(c.get("componentType")) != "HostSystem").count();

    // ---------------- VCF Operations and the fleet
    let site = json!({
        "version": ctx.version, "node": text(d.node_status.get("status")), "roles": text(d.session.get("roles")),
        "fleet": first(&d.fleet, &["system.currentVersion", "version"]), "target": text(at(&d.fleet, "system.targetVersion")),
        "available": text(at(&d.fleet, "system.availableTargetVersions")), "up": at(&d.fleet, "health.up"), "fleetAddr": text(d.fleet.get("address")),
        "fleetErrors": d.fleet_errors.iter().map(|(w, e)| format!("{w}: {e}")).collect::<Vec<_>>().join("; "),
        "integrations": d.adapters.len(), "adapters": d.monitored.len(),
        "adapterProblems": d.monitored.iter().filter(|a| !text(a.get("messageFromAdapterInstance")).is_empty()).count(),
        "instances": m.instances.len(), "domains": d.domains.len(),
        "fleetComponents": comp_scope("FLEET"), "instanceComponents": comp_scope("INSTANCE"), "nodes": nodes.len(),
        "services": svc_rows.len(), "hosts": d.hosts.len(), "certs": d.certificates.len(), "certsExpired": n_expired_certs, "certsExpiring": n_expiring_certs,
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
        r.s("Fleet Lifecycle errors", v, "fleetErrors");
        r.i("VCF integrations", v, "integrations");
        r.i("Adapter instances", v, "adapters");
        r.i("Adapter instances reporting a problem", v, "adapterProblems");
        r.i("VCF instances", v, "instances");
        r.i("Domains", v, "domains");
        r.i("Fleet components", v, "fleetComponents");
        r.i("Instance components", v, "instanceComponents");
        r.i("Component nodes", v, "nodes");
        r.i("Management services", v, "services");
        r.i("ESX hosts", v, "hosts");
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
        let ar = v.get("adapterRes").unwrap_or(&Value::Null);
        let inst = text(v.get("name"));
        let doms: Vec<&Value> = m.domains.iter().filter(|x| !inst.is_empty() && text(x.get("instance")) == inst).collect();
        r.s("Instance", v, "name");
        r.s("SDDC Manager", v, "sddc");
        r.s("SDDC Manager UUID", v, "uuid");
        r.t("VCF version", { let x = prop(ar, "configuration|VCF_Version"); if x.is_empty() { text(at(v, "sddcVersion")) } else { x } });
        r.t("Health", { let h = text(at(v, "deployment.resourceHealth")); if h.is_empty() { text(at(v, "sddcApp.resourceHealth")) } else { h } });
        r.s("Management vCenter", v, "mgmtVc");
        r.n("Domains", if v.is_null() { None } else { Some(doms.len() as i64) });
        r.n("Workload domains", if v.is_null() { None } else { Some(doms.iter().filter(|x| text(x.get("type")) == "Workload").count() as i64) });
        r.s("VCF Services Runtime", v, "runtimes");
        r.s("VCF integration", a, "resourceKey.name");
        r.t("Integration collection", collection_status(ar));
        r.s("Integration message", a, "messageFromAdapterInstance");
        r.ms("Last collected", a, "lastCollected");
        r.i("Resources collected", a, "numberOfResourcesCollected");
        r.t("Primary", yes_no(boolean(l.get("isPrimary"))));
        r.s("SDDC group", l, "sddcGroupName");
        r.s("SDDC group FQDN", l, "sddcGroupFqdn");
        r.s("SDDC Lifecycle", l, "fqdn");
        r.s("Software depot", l, "fleetDepot.fqdn");
        r.s("Lifecycle status", l, "status");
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
        r.ms("SDDC group certificate expires", l, "_groupCertExpiry");
        r.ms("Software depot certificate expires", l, "_depotCertExpiry");
    }));
    let doms: Vec<Value> = m
        .domains
        .iter()
        .map(|x| {
            let ids: Vec<String> = crate::jsheet::arr(x, "ids").iter().map(|i| text(Some(i))).filter(|i| !i.is_empty()).collect();
            let certs: Vec<&Value> = d.certificates.iter().filter(|c| ids.contains(&text(c.get("domainId")))).collect();
            let pws: Vec<&Value> = d.passwords.iter().filter(|p| ids.contains(&text(p.get("vcfDomainId")))).collect();
            let mut x = x.clone();
            x["certs"] = json!(certs.len());
            x["certsBad"] = json!(certs.iter().filter(|c| cert_days(c).is_some_and(|y| y <= ctx.cert_warn_days as i64)).count());
            let vc = text(x.get("vc"));
            let hs: Vec<&Value> = d.hosts.iter().filter(|h| !vc.is_empty() && host_of(&prop(h, "summary|parentVcenter")) == vc).collect();
            let set = |f: &dyn Fn(&Value) -> String| hs.iter().map(|h| f(h)).filter(|x| !x.is_empty()).collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(", ");
            x["hosts"] = json!(hs.len());
            x["clusters"] = json!(set(&|h| prop(h, "summary|parentCluster")));
            x["esxVersions"] = json!(set(&|h| { let v = prop(h, "summary|version_4d"); if v.is_empty() { prop(h, "summary|version") } else { v } }));
            x["pws"] = json!(pws.len());
            x["pwsBad"] = json!(pws.iter().filter(|p| pw_days(p).is_some_and(|y| y <= ctx.password_warn_days as i64) || text(p.get("status")) == "EXPIRED").count());
            x
        })
        .collect();
    out.push(sheet("vcfopsDomain", &doms, ctx, |r, v| {
        r.s("Instance", v, "instance");
        r.s("Domain", v, "name");
        r.s("Type", v, "type");
        r.s("Domain ID", v, "id");
        r.s("vCenter", v, "vc");
        r.s("NSX Manager", v, "nsx");
        r.s("vCenter version", v, "vcVersion");
        r.s("NSX version", v, "nsxVersion");
        r.s("Principal storage", v, "datastore");
        r.t("Management SSO domain", match text(v.get("sso")).to_lowercase().as_str() { "true" => "Yes", "false" => "No", _ => "" });
        r.s("Clusters", v, "clusters");
        r.n("ESX hosts", if v.is_null() { None } else { int(v.get("hosts")) });
        r.s("ESX versions", v, "esxVersions");
        r.s("State in VCF", v, "vcfState");
        r.s("State in VCF Operations", v, "state");
        r.s("Health", v, "health");
        r.s("Collection status", v, "collection");
        r.i("Certificates", v, "certs");
        r.i("Certificates expired or expiring", v, "certsBad");
        r.i("Password accounts", v, "pws");
        r.i("Passwords expired or expiring", v, "pwsBad");
    }));

    // ---------------- deployed components, management services, versions
    out.push(sheet("vcfopsComponent", &all_comps, ctx, |r, v| {
        r.t("Scope", scope_name(&text(v.get("scope"))));
        r.s("Instance", v, "_instance");
        r.s("Domain", v, "_domain");
        r.s("Cluster", v, "_cluster");
        r.s("Component", v, "_name");
        r.s("Version", v, "version");
        r.s("Type", v, "componentType");
        r.t("Deployment", deployment_name(&text(v.get("deploymentType"))));
        r.s("Size", v, "size");
        r.t("FQDN", { let f = text(v.get("fqdn")); if text(v.get("componentType")) == "HostSystem" { ctx.host(&f) } else { f } });
        r.s("Status", v, "_status");
        r.s("Health", v, "_health");
        r.n("Nodes", if v.is_null() { None } else { int(v.get("_nodes")) });
        r.s("vCenter", v, "vcenter.fqdn");
        r.s("VCF Services Runtime", v, "vspCluster.fqdn");
        r.s("Runtime cluster type", v, "vspCluster.type");
        r.s("Import status", v, "importStatus");
        r.ms("Certificate expires", v, "_certExpiry");
        r.n("Certificate days left", ctx.days_to(ms_of(v, "_certExpiry")));
        r.s("Component ID", v, "id");
        r.s("Source", v, "_source");
    }));
    out.push(sheet("vcfopsComponentNode", &nodes, ctx, |r, v| {
        r.s("Component", v, "_component");
        r.s("Node", v, "name");
        r.s("Instance", v, "_instance");
        r.s("Domain", v, "_domain");
        r.s("Cluster", v, "_cluster");
        r.s("Node type", v, "nodeType");
        r.s("FQDN", v, "fqdn");
        r.s("IP address", v, "ipAddress");
        r.s("Version", v, "version");
        r.s("Size", v, "size");
        r.s("Status", v, "status");
        r.s("Health", v, "_health");
        r.s("Source", v, "_source");
    }));
    out.push(sheet_ordered("vcfopsMgmtService", &svc_rows, ctx, |r, v| {
        r.s("Scope", v, "scope");
        r.s("Instance", v, "instance");
        r.s("Service", v, "service");
        r.s("Version", v, "version");
        r.s("Type", v, "type");
        r.s("VCF Services Runtime", v, "runtime");
        r.s("Cluster type", v, "clusterType");
        r.s("Health", v, "health");
        r.s("Collection status", v, "collection");
        r.s("Status", v, "status");
        r.s("Parts", v, "parts");
        r.s("FQDN", v, "fqdn");
        r.s("Registered in VCF Operations", v, "registered");
        r.s("Endpoint", v, "endpoint");
        r.s("Certificate subject", v, "certSubject");
        r.ms("Certificate expires", v, "certExpiry");
        r.n("Certificate days left", ctx.days_to(ms_of(v, "certExpiry")));
        r.s("Source", v, "source");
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
        r.t("Expiry state", {
            let st = text(v.get("status"));
            if st == "EXPIRED" {
                "Expired"
            } else if v.is_null() || ms_of(v, "expiryDate").is_some() {
                expiry_state(ctx, ms_of(v, "expiryDate"), ctx.password_warn_days)
            } else {
                "No expiry date"
            }
        });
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

    // ---------------- what VCF Operations monitors (adapter instances) and its VCF inventory
    out.push(sheet("vcfopsAdapterInstance", &d.monitored, ctx, |r, v| {
        let k = adapter_kind_of(v);
        r.t("Adapter type", d.kinds.get(&k).cloned().filter(|n| !n.is_empty()).unwrap_or_else(|| k.clone()));
        r.s("Name", v, "resourceKey.name");
        r.t("Target", adapter_target(v));
        r.t("Instance", adapter_instance(v, &m));
        r.s("Collector", v, "collectorId");
        r.ms("Last collected", v, "lastCollected");
        r.n("Minutes since collection", ms_of(v, "lastCollected").map(|x| ((ctx.now_ms - x) / 60_000).max(0)));
        r.i("Resources collected", v, "numberOfResourcesCollected");
        r.i("Metrics collected", v, "numberOfMetricsCollected");
        r.s("Message", v, "messageFromAdapterInstance");
        r.s("Adapter kind", v, "resourceKey.adapterKindKey");
        r.s("ID", v, "id");
    }));
    let is_host = |r: &Value| { let k = text(r.pointer("/resourceKey/resourceKindKey")).to_lowercase(); k.contains("host") && !k.contains("vcenter") && !k.contains("cluster") };
    out.push(sheet("vcfopsInventory", &d.inventory, ctx, |r, v| {
        let name = text(v.pointer("/resourceKey/name"));
        r.s("Resource kind", v, "resourceKey.resourceKindKey");
        r.t("Name", if is_host(v) { ctx.host(&name) } else { name.clone() });
        r.s("Health", v, "resourceHealth");
        r.f("Health score", crate::jsheet::num(v.get("resourceHealthValue")));
        r.t("State", crate::jsheet::join(v, "resourceStatusStates", |s| text(s.get("resourceState"))));
        r.t("Collection status", crate::jsheet::join(v, "resourceStatusStates", |s| text(s.get("resourceStatus"))));
        r.t("Adapter instance", crate::jsheet::join(v, "resourceStatusStates", |s| m.adapter.get(&text(s.get("adapterInstanceId"))).cloned().unwrap_or_default()));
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

    // ---------------- VCF Operations configuration
    let group_of = |c: &Value| -> String {
        let id = text(c.get("id"));
        d.collector_groups.iter().filter(|g| crate::jsheet::arr(g, "collectorId").iter().any(|x| text(Some(x)) == id)).map(|g| text(g.get("name"))).collect::<Vec<_>>().join(", ")
    };
    out.push(sheet("vcfopsCollector", &d.collectors, ctx, |r, v| {
        r.s("Collector", v, "name");
        r.s("Host", v, "hostName");
        r.s("State", v, "state");
        r.s("Version", v, "version");
        r.b("Local (analytics node)", v, "local");
        r.ms("Last heartbeat", v, "lastHeartbeat");
        r.t("Collector groups", if v.is_null() { String::new() } else { group_of(v) });
        r.s("ID", v, "id");
    }));
    out.push(sheet("vcfopsSolution", &d.solutions, ctx, |r, v| {
        r.s("Solution", v, "name");
        r.s("Version", v, "version");
        r.s("Vendor", v, "vendor");
        r.t("Adapter kinds", crate::jsheet::join(v, "adapterKindKeys", |k| text(Some(k))));
        r.s("Description", v, "description");
        r.s("ID", v, "id");
    }));
    out.push(sheet("vcfopsLicense", &d.licenses, ctx, |r, v| {
        r.t("License key", first(v, &["licenseKey", "key"]));
        r.t("Edition", first(v, &["edition", "licenseType", "productName"]));
        r.t("Capacity", first(v, &["capacity", "quantity"]));
        r.t("Usage", first(v, &["usage", "used"]));
        r.ms("Expiry", v, "expirationDate");
        r.t("Solution", first(v, &["solutionId", "solutionName"]));
    }));
    out.push(sheet("vcfopsAuthSource", &d.auth_sources, ctx, |r, v| {
        r.s("Source", v, "name");
        r.t("Type", first(v, &["sourceType.name", "sourceType.id", "type"]));
        r.t("Host", crate::jsheet::arr(v, "property").iter().find(|p| { let n = text(p.get("name")).to_lowercase(); n.contains("host") || n == "url" }).map(|p| text(p.get("value"))).unwrap_or_default());
        r.t("Base DN", crate::jsheet::arr(v, "property").iter().find(|p| text(p.get("name")).to_lowercase().contains("basedomain") || text(p.get("name")).to_lowercase().contains("base-dn") || text(p.get("name")).to_lowercase() == "basedn").map(|p| text(p.get("value"))).unwrap_or_default());
        r.s("ID", v, "id");
    }));
    out.push(sheet("vcfopsOutbound", &d.outbound, ctx, |r, v| {
        r.s("Plugin", v, "name");
        r.s("Type", v, "pluginTypeId");
        r.b("Enabled", v, "enabled");
        r.t("Settings", crate::jsheet::join(v, "configValues", |c| format!("{}={}", text(c.get("name")), text(c.get("value")))));
    }));
    out.push(sheet("vcfopsPolicy", &d.ops_policies, ctx, |r, v| {
        r.s("Policy", v, "name");
        r.b("Default", v, "defaultPolicy");
        r.s("Description", v, "description");
        r.ms("Last modified", v, "lastModifiedDate");
        r.s("ID", v, "id");
    }));

    // ---------------- health and metadata
    let h = health(d, &m, &all_comps, ctx);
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
    let bp = bp.trim_matches('/');
    format!("{addr}{}{}", if port.is_empty() || port == "443" { String::new() } else { format!(":{port}") }, if bp.is_empty() { String::new() } else { format!("/{bp}") })
}

/// Management Services adapter resource kind -> (service, scope, registered service type, Fleet
/// Lifecycle component type).
fn vmsp_service(kind: &str) -> Option<(&'static str, &'static str, &'static str, &'static str)> {
    Some(match kind {
        "vcf-fleet-lcm" => ("Fleet Lifecycle", "Fleet", "VCF_FLEET_LCM", "VCF_FLEET_LCM"),
        "vcf-fleet-depot" => ("Software Depot", "Fleet", "VCF_FDS", "VCF_FLEET_DEPOT"),
        "salt-raas" => ("Salt RaaS", "Fleet", "VCF_SALT_RAAS", "SALT_RAAS"),
        "ops-logs" => ("Log Management", "Fleet", "", "OPS_LOGS"),
        "vcf-sddc-lcm" => ("SDDC Lifecycle", "Instance", "VCF_SDDC_LCM", "VCF_SDDC_LCM"),
        "salt" => ("Salt Master", "Instance", "", "SALT"),
        "vidb" => ("VCF Identity Broker", "Instance", "VIDB", "VIDB"),
        "telemetry-acceptor" => ("Telemetry", "Instance", "", "TELEMETRY_ACCEPTOR"),
        "vcf-obs-data-platform" => ("Real-time Metrics", "Instance", "VCF_VODAP", "VCFMS_METRICS_STORE"),
        "vsp" => ("VCF Services Runtime", "Instance", "VCF_VSP", "VSP"),
        _ => return None,
    })
}

/// "Sat Jun 17 01:29:43 GMT+03:00 2028" (a Java date) -> epoch ms.
fn java_date_ms(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_str(s.trim(), "%a %b %d %H:%M:%S GMT%:z %Y").ok().map(|d| d.timestamp_millis())
}

/// Management services: what the Management Services adapter sees on each VCF Services Runtime
/// cluster (with the version and endpoint VCF Operations has registered for it and Fleet
/// Lifecycle's view when it answered), then registered services and Fleet Lifecycle runtime
/// components that matched none of them.
fn mgmt_services(d: &Data, m: &Map, comps: &[Value]) -> Vec<Value> {
    let mut used_reg = std::collections::HashSet::new();
    let mut used_comp = std::collections::HashSet::new();
    let mut rows = Vec::new();
    let mut apps: Vec<&Value> = d.inventory.iter().filter(|r| adapter_kind_of(r).eq_ignore_ascii_case("VMSP") && vmsp_service(&kind_of(r)).is_some()).collect();
    apps.sort_by_key(|r| (vmsp_service(&kind_of(r)).map(|x| x.1 != "Fleet").unwrap_or(true), vmsp_service(&kind_of(r)).map(|x| x.0).unwrap_or(""), resource_name_of(r)));
    for r in apps {
        let (name, scope, reg_type, fleet_type) = vmsp_service(&kind_of(r)).unwrap_or_default();
        let aid = text(r.pointer("/resourceStatusStates/0/adapterInstanceId"));
        let adapter = d.monitored.iter().find(|a| text(a.get("id")) == aid);
        let cluster_name = adapter.map(|a| { let h = host_of(&ident(a, "VMSP_API_HOST")); if h.is_empty() { host_of(&text(a.pointer("/resourceKey/name"))) } else { h } }).unwrap_or_default();
        let cluster = inventory_of(d, "VMSP_CLUSTER").find(|c| host_of(&text(c.pointer("/resourceKey/name"))) == cluster_name);
        let inst = adapter.map(|a| adapter_instance(a, m)).unwrap_or_default();
        // registered endpoint: same type, on this cluster when several
        let regs: Vec<(usize, &Value)> = d.services.iter().enumerate().filter(|(i, s)| !reg_type.is_empty() && !used_reg.contains(i) && text(s.get("type")) == reg_type).collect();
        let reg = regs.iter().find(|(_, s)| host_of(&text(s.get("address"))) == cluster_name).or(if regs.len() == 1 { regs.first() } else { None }).copied();
        if let Some((i, _)) = reg {
            used_reg.insert(i);
        }
        let fl: Vec<(usize, &Value)> = comps.iter().enumerate().filter(|(i, c)| !used_comp.contains(i) && text(c.get("componentType")) == fleet_type).collect();
        let fc = fl.iter().find(|(_, c)| host_of(&text(at(c, "vspCluster.fqdn"))) == cluster_name).or(if fl.len() == 1 { fl.first() } else { None }).copied();
        if let Some((i, _)) = fc {
            used_comp.insert(i);
        }
        let s = reg.map(|x| x.1.clone()).unwrap_or(Value::Null);
        let c = fc.map(|x| x.1.clone()).unwrap_or(Value::Null);
        let parts: Vec<String> = d.vmsp_children.get(&text(r.get("identifier"))).map(|k| k.iter().map(resource_name_of).collect()).unwrap_or_default();
        // the runtime's own certificate (cluster properties) for the runtime row
        let (cert_subject, cert_exp) = if kind_of(r) == "vsp" {
            (cluster.map(|c| prop(c, "CertificateSummaryPropGroup:Primary|IssuerDn")).map(|x| if x.is_empty() { x } else { format!("issued by {x}") }).unwrap_or_default(), cluster.and_then(|c| java_date_ms(&prop(c, "CertificateSummaryPropGroup:Primary|EndDate"))).map(|x| json!(x)).unwrap_or(Value::Null))
        } else {
            (text(s.get("_certSubject")), s.get("_certExpiry").cloned().unwrap_or(Value::Null))
        };
        let version = [text(c.get("version")), text(s.get("version"))].into_iter().find(|x| !x.is_empty()).unwrap_or_default();
        let fqdn = [text(c.get("fqdn")), host_of(&text(s.get("address")))].into_iter().find(|x| !x.is_empty()).unwrap_or_default();
        rows.push(json!({"scope": scope, "instance": if scope == "Fleet" { String::new() } else { inst }, "service": name, "version": version, "type": kind_of(r),
            "runtime": cluster_name, "clusterType": prop(r, "summary|clusterType"), "health": text(r.get("resourceHealth")), "collection": collection_status(r),
            "status": text(c.get("_status")), "parts": parts.join(", "), "fqdn": fqdn,
            "registered": if reg.is_some() { "Yes" } else { "No" }, "endpoint": endpoint(&s), "certSubject": cert_subject, "certExpiry": cert_exp, "source": "VCF Operations (Management Services)"}));
    }
    // Fleet Lifecycle components on the runtime that the Management Services adapter did not show
    for (i, c) in comps.iter().enumerate() {
        if used_comp.contains(&i) || !(text(c.get("deploymentType")) == "VSP" || text(c.get("componentType")) == "VSP") {
            continue;
        }
        let fq = text(c.get("fqdn")).to_lowercase();
        let reg = d.services.iter().enumerate().find(|(j, s)| !used_reg.contains(j) && !fq.is_empty() && host_of(&text(s.get("address"))) == fq);
        if let Some((j, _)) = reg {
            used_reg.insert(j);
        }
        let s = reg.map(|x| x.1.clone()).unwrap_or(Value::Null);
        rows.push(json!({"scope": scope_name(&text(c.get("scope"))), "instance": c["_instance"], "service": c["_name"], "version": text(c.get("version")), "type": text(c.get("componentType")),
            "runtime": text(at(c, "vspCluster.fqdn")), "clusterType": text(at(c, "vspCluster.type")), "health": "", "collection": "", "status": text(c.get("_status")), "parts": "", "fqdn": text(c.get("fqdn")),
            "registered": if reg.is_some() { "Yes" } else { "No" }, "endpoint": endpoint(&s), "certSubject": text(s.get("_certSubject")), "certExpiry": s.get("_certExpiry").cloned().unwrap_or(Value::Null), "source": "Fleet Lifecycle"}));
    }
    // registered services that matched nothing above
    for (i, s) in d.services.iter().enumerate() {
        if used_reg.contains(&i) {
            continue;
        }
        let (name, scope) = service_component(&text(s.get("type"))).map(|(n, sc)| (n.to_string(), sc)).unwrap_or_else(|| (first(s, &["name", "key"]), ""));
        // a service whose address is a VCF Services Runtime cluster runs there
        let addr = host_of(&text(s.get("address")));
        let rt = d.monitored.iter().find(|a| adapter_kind_of(a).eq_ignore_ascii_case("VMSP") && !addr.is_empty() && (host_of(&ident(a, "VMSP_API_HOST")) == addr || host_of(&text(a.pointer("/resourceKey/name"))) == addr));
        let (inst, runtime, ctype) = match rt {
            Some(a) => (if scope == "Fleet" { String::new() } else { adapter_instance(a, m) }, addr.clone(), inventory_of(d, "VMSP_CLUSTER").find(|c| host_of(&text(c.pointer("/resourceKey/name"))) == addr).map(|c| prop(c, "summary|clusterType")).unwrap_or_default()),
            None => (String::new(), String::new(), String::new()),
        };
        rows.push(json!({"scope": scope, "instance": inst, "service": name, "version": text(s.get("version")), "type": text(s.get("type")), "runtime": runtime, "clusterType": ctype, "health": "", "collection": "",
            "status": "", "parts": "", "fqdn": host_of(&text(s.get("address"))), "registered": "Yes", "endpoint": endpoint(s), "certSubject": text(s.get("_certSubject")),
            "certExpiry": s.get("_certExpiry").cloned().unwrap_or(Value::Null), "source": "VCF Operations (registered service)"}));
    }
    rows
}

fn resource_name_of(r: &Value) -> String {
    text(r.pointer("/resourceKey/name"))
}

/// Deployed components: Fleet Lifecycle's list, then what VCF Operations knows that Fleet
/// Lifecycle did not list: the applications Infrastructure Health monitors (SDDC Manager,
/// vCenter, NSX, vSAN, the VCF Operations components) and the management services registered in
/// VCF Operations, merged when they are the same component on the same address.
fn ops_components(d: &Data, m: &Map, fleet: &[Value], ctx: &Ctx) -> Vec<Value> {
    let mut out: Vec<Value> = fleet.to_vec();
    let have = |out: &Vec<Value>, name: &str, fq: &str| out.iter().any(|c| !fq.is_empty() && text(c.get("fqdn")).eq_ignore_ascii_case(fq) && text(c.get("_name")).eq_ignore_ascii_case(name));
    let self_host = host_of(&ctx.server);
    let place = |fq: &str| place_of(m, fq);
    // instance of a VCF Services Runtime / Real-time Metrics address (by the SDDC Manager UUID its adapter names)
    let instance_by_uuid = |uuid: &str| m.instances.iter().find(|i| !uuid.is_empty() && text(i.get("uuid")).eq_ignore_ascii_case(uuid)).map(|i| text(i.get("name"))).unwrap_or_default();
    let instance_of_service = |fq: &str| -> String {
        for a in &d.monitored {
            let k = adapter_kind_of(a);
            let host = host_of(&first(a, &["resourceKey.name"]));
            let (h2, uuid) = match k.as_str() {
                "VMSP" => (host_of(&ident(a, "VMSP_API_HOST")), ident(a, "VCF_UUID")),
                "VCF_OBS_DATA_PLATFORM" => (host_of(&ident(a, "VODAP_VMSP_BASE_URL")), ident(a, "SDDC_MANAGER_UUID")),
                _ => continue,
            };
            if !fq.is_empty() && (h2 == fq || host == fq) {
                return instance_by_uuid(&uuid);
            }
        }
        String::new()
    };
    let mut rows: Vec<Value> = Vec::new();
    // registered services (they carry versions)
    for sv in &d.services {
        let t = text(sv.get("type"));
        let (name, scope) = service_component(&t).map(|(n, s)| (n.to_string(), s)).unwrap_or_else(|| (first(sv, &["name", "key"]), ""));
        let fq = host_of(&text(sv.get("address")));
        let inst = if scope == "Instance" { instance_of_service(&fq) } else { String::new() };
        rows.push(json!({"scope": if scope == "Fleet" { "FLEET" } else if scope == "Instance" { "INSTANCE" } else { "" }, "_instance": inst, "_domain": "", "_name": name, "version": text(sv.get("version")),
            "componentType": t, "fqdn": fq, "_health": "", "_status": "", "_certExpiry": sv.get("_certExpiry").cloned().unwrap_or(Value::Null), "_source": "VCF Operations (registered service)"}));
    }
    // applications Infrastructure Health monitors
    for (kind, name) in APPS {
        for r in inventory_of(d, kind) {
            let mut fq = app_host(r);
            if *kind == "ARIA_OPS_APP" && (fq == "localhost" || fq.is_empty()) {
                fq = self_host.clone();
            }
            let mut ver = if *kind == "ARIA_OPS_APP" && fq == self_host { ctx.version.clone() } else { version_prop(r) };
            if ver.is_empty() && *kind == "NSX_T_APP" {
                // the NSX adapter instance names the NSX version
                ver = d.monitored.iter().find(|a| adapter_kind_of(a) == "NSXTAdapter" && host_of(&ident(a, "NSXTHOST")) == fq).map(|a| ident(a, "NSX_VERSION")).unwrap_or_default();
            }
            // same component already listed by a registered service: add the health there
            if let Some(x) = rows.iter_mut().find(|x| text(x.get("fqdn")) == fq && text(x.get("_name")).eq_ignore_ascii_case(name)) {
                x["_health"] = json!(text(r.get("resourceHealth")));
                if text(x.get("version")).is_empty() {
                    x["version"] = json!(ver);
                }
                continue;
            }
            let (inst, dom) = place(&fq);
            let scope = if ["SDDC_MANAGER_APP", "VC_APP", "NSX_T_APP", "VSAN_APP"].contains(kind) { "INSTANCE" } else { "FLEET" };
            rows.push(json!({"scope": scope, "_instance": inst, "_domain": dom, "_name": name, "version": ver, "componentType": kind, "fqdn": fq,
                "_health": text(r.get("resourceHealth")), "_status": collection_status(r), "_certExpiry": null, "_source": "VCF Operations (Infrastructure Health)"}));
        }
    }
    // Avi Load Balancer controller clusters the Avi adapter reports
    for c in d.nodes.iter().filter(|r| kind_of(r).eq_ignore_ascii_case("ControllerCluster")) {
        let fq = avi_host(c);
        let (inst, dom) = avi_place(d, m, &fq);
        let st = prop(c, "Status|ClusterState");
        rows.push(json!({"scope": if inst.is_empty() { "" } else { "INSTANCE" }, "_instance": inst, "_domain": dom, "_name": "Avi Load Balancer", "version": prop(c, "Configuration|AviVersion"),
            "componentType": "ControllerCluster", "fqdn": fq, "_health": text(c.get("resourceHealth")), "_status": if st.is_empty() { collection_status(c) } else { pretty(&st) },
            "_certExpiry": null, "_source": "VCF Operations (Avi adapter)"}));
    }
    // ESX hosts the vCenter adapters report
    let mut hosts: Vec<&Value> = d.hosts.iter().collect();
    hosts.sort_by_key(|h| (prop(h, "summary|parentVcenter"), prop(h, "summary|parentCluster"), text(h.pointer("/resourceKey/name"))));
    for h in hosts {
        let vc = host_of(&prop(h, "summary|parentVcenter"));
        let (inst, dom) = place(&vc);
        let ver = { let v = prop(h, "summary|version_4d"); if v.is_empty() { prop(h, "summary|version") } else { v } };
        let st = [prop(h, "runtime|connectionState"), prop(h, "runtime|maintenanceState").replace("notInMaintenance", ""), prop(h, "runtime|powerState")].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ");
        rows.push(json!({"scope": "INSTANCE", "_instance": inst, "_domain": dom, "_cluster": prop(h, "summary|parentCluster"), "_name": "ESX", "version": ver, "componentType": "HostSystem",
            "fqdn": text(h.pointer("/resourceKey/name")), "_health": text(h.get("resourceHealth")), "_status": st,
            "vcenter": {"fqdn": vc}, "_certExpiry": null, "_source": "VCF Operations (vCenter adapter)"}));
    }
    for x in rows {
        if !have(&out, &text(x.get("_name")), &text(x.get("fqdn"))) {
            out.push(x);
        }
    }
    out
}

/// Instance and domain of an address: SDDC Manager, a domain's vCenter or NSX Manager.
fn place_of(m: &Map, fq: &str) -> (String, String) {
    if let Some(i) = m.instances.iter().find(|i| !fq.is_empty() && text(i.get("sddc")) == fq) {
        return (text(i.get("name")), String::new());
    }
    if let Some(x) = m.domains.iter().find(|x| !fq.is_empty() && (text(x.get("vc")) == fq || text(x.get("nsx")) == fq)) {
        return (text(x.get("instance")), text(x.get("name")));
    }
    (String::new(), String::new())
}

/// "CLUSTER_ACTIVE" -> "Cluster active".
fn pretty(s: &str) -> String {
    let s = s.replace('_', " ").to_lowercase();
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Address of an Avi controller cluster or node (the cluster's host name).
fn avi_host(r: &Value) -> String {
    let h = host_of(&ident(r, "Avi_Hostname"));
    if h.is_empty() { host_of(&prop(r, "Configuration|ClusterFQDN")) } else { h }
}

/// Instance and domain of an Avi controller cluster: the NSX Manager and SDDC Manager its
/// adapter instance names.
fn avi_place(d: &Data, m: &Map, host: &str) -> (String, String) {
    let Some(a) = d.monitored.iter().find(|a| adapter_kind_of(a).eq_ignore_ascii_case("AviAdapter") && !host.is_empty() && host_of(&ident(a, "Avi_Hostname")) == host) else {
        return (String::new(), String::new());
    };
    let (inst, dom) = place_of(m, &host_of(&ident(a, "NSXTHOST")));
    if inst.is_empty() { (adapter_instance(a, m), dom) } else { (inst, dom) }
}

/// "12.0" -> 12, for capacities VCF Operations reports as decimals.
fn num(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|x| x.is_finite() && *x > 0.0)
}

/// Nodes of the deployed components: Fleet Lifecycle's lists, then the appliance nodes VCF
/// Operations knows that Fleet Lifecycle did not list (VCF Operations' own nodes and cloud
/// proxies, NSX Manager nodes, Avi controllers, VCF Services Runtime nodes). `_compFqdn` is the
/// address of the component a VCF Operations node belongs to.
fn component_nodes(d: &Data, m: &Map, fleet: &[Value], ctx: &Ctx) -> Vec<Value> {
    let mut out: Vec<Value> = fleet
        .iter()
        .flat_map(|c| {
            crate::jsheet::arr(c, "nodes").into_iter().map(|n| {
                let mut n = n.clone();
                n["_component"] = c["_name"].clone();
                n["_instance"] = json!(m.instance_of_lcm.get(&text(n.get("sddcLcmId"))).cloned().unwrap_or_else(|| text(c.get("_instance"))));
                n["_source"] = json!("Fleet Lifecycle");
                n
            }).collect::<Vec<_>>()
        })
        .collect();
    let is_ip = |s: &str| s.parse::<std::net::IpAddr>().is_ok();
    let split = |s: &str| -> (String, String) { if is_ip(s) { (String::new(), s.to_string()) } else { (s.to_string(), String::new()) } };
    let nodes_of = |kind: &'static str| d.nodes.iter().filter(move |r| kind_of(r).eq_ignore_ascii_case(kind));
    let or = |a: String, b: String| if a.is_empty() { b } else { a };
    let mut rows: Vec<Value> = Vec::new();
    // VCF Operations: analytics nodes and cloud proxies
    let self_host = host_of(&ctx.server);
    let clusters: Vec<&Value> = nodes_of("vC-Ops-Cluster").collect();
    let cluster = if clusters.len() == 1 { resource_name_of(clusters[0]) } else { String::new() };
    for (kind, ntype) in [("vC-Ops-Node", "Analytics node"), ("Cloud-Proxy", "Cloud proxy")] {
        for r in nodes_of(kind) {
            let (fq, ip) = split(&host_of(&ident(r, "NODEHOST")));
            rows.push(json!({"_component": "VCF Operations", "_compFqdn": self_host, "name": resource_name_of(r), "_instance": "", "_domain": "", "_cluster": cluster, "nodeType": ntype,
                "fqdn": fq, "ipAddress": ip, "version": prop(r, "build_number"), "size": num(&prop(r, "config|numOfvCpus")).map(|c| format!("{c:.0} vCPU")).unwrap_or_default(),
                "status": collection_status(r), "_health": health_of(Some(r)), "_source": "VCF Operations (self monitoring)"}));
        }
    }
    // NSX Manager nodes
    for r in nodes_of("ManagementNode") {
        let cu = ident(r, "MANAGEMENT_CLUSTER_UUID");
        let vip = nodes_of("ManagementCluster").find(|c| !cu.is_empty() && ident(c, "MANAGEMENT_CLUSTER_UUID") == cu).map(|c| host_of(&ident(c, "NSXTHOST"))).unwrap_or_default();
        let (inst, dom) = place_of(m, &vip);
        let t = if prop(r, "HasVipAssigned").eq_ignore_ascii_case("true") { "Manager node, holds the VIP" } else { "Manager node" };
        let st = prop(r, "ConnectivityStatus|ManagerConnectivityProperty");
        rows.push(json!({"_component": "NSX Manager", "_compFqdn": vip, "name": resource_name_of(r), "_instance": inst, "_domain": dom, "_cluster": vip, "nodeType": t,
            "fqdn": or(prop(r, "FQDN"), resource_name_of(r)), "ipAddress": or(prop(r, "ManagementIP"), ident(r, "ID")), "version": prop(r, "NSXTManagerNodeVersion"),
            "size": pretty(&prop(r, "FormFactor")), "status": if st.is_empty() { collection_status(r) } else { pretty(&st) }, "_health": health_of(Some(r)), "_source": "VCF Operations (NSX adapter)"}));
    }
    // Avi Load Balancer controllers
    for r in nodes_of("AviControllerNode") {
        let ch = avi_host(r);
        let cu = ident(r, "AVI_CLUSTER_UUID");
        let cname = nodes_of("ControllerCluster").find(|c| !cu.is_empty() && ident(c, "AVI_CLUSTER_UUID") == cu).map(|c| or(prop(c, "Configuration|ClusterName"), resource_name_of(c))).unwrap_or_default();
        let (inst, dom) = avi_place(d, m, &ch);
        let role = match prop(r, "Configuration|NodeRole").to_uppercase().as_str() {
            "CLUSTER_LEADER" => "Controller, leader",
            "CLUSTER_FOLLOWER" => "Controller, follower",
            _ => "Controller",
        };
        let name = or(prop(r, "Configuration|NodeName"), resource_name_of(r));
        let (fq, ip) = split(&name);
        let st = prop(r, "Status|NodeStatus");
        rows.push(json!({"_component": "Avi Load Balancer", "_compFqdn": ch, "name": name, "_instance": inst, "_domain": dom, "_cluster": or(ch, cname), "nodeType": role,
            "fqdn": fq, "ipAddress": or(prop(r, "Configuration|NodeIP"), or(ident(r, "AVI_NODE_IP"), ip)), "version": or(prop(r, "Configuration|AviNodeVersion"), ident(r, "AVI_NODE_VERSION")),
            "size": "", "status": if st.is_empty() { collection_status(r) } else { pretty(&st) }, "_health": health_of(Some(r)), "_source": "VCF Operations (Avi adapter)"}));
    }
    // VCF Services Runtime nodes (Management Services adapter); a stale copy without a node UUID
    // gives way to the real one
    let mut vn: Vec<&Value> = inventory_of(d, "vmsp-platform-node").collect();
    vn.sort_by_key(|r| (ident(r, "nodeUUID").is_empty(), resource_name_of(r)));
    let mut seen = std::collections::HashSet::new();
    for r in vn {
        let name = resource_name_of(r);
        let cl = host_of(&ident(r, "clusterIdentifier"));
        if !seen.insert((cl.clone(), name.to_lowercase())) {
            continue;
        }
        let inst = d
            .monitored
            .iter()
            .find(|a| adapter_kind_of(a).eq_ignore_ascii_case("VMSP") && !cl.is_empty() && (host_of(&ident(a, "VMSP_API_HOST")) == cl || host_of(&text(a.pointer("/resourceKey/name"))) == cl))
            .map(|a| adapter_instance(a, m))
            .unwrap_or_default();
        let ct = prop(r, "summary|clusterType");
        let size = [num(&prop(r, "cpu|cpu_capacity")).map(|c| format!("{c:.0} vCPU")), num(&prop(r, "memory|mem_capacity")).map(|g| format!("{:.1} GiB memory", g / 1024.0))]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ");
        rows.push(json!({"_component": "VCF Services Runtime", "_compFqdn": cl, "name": name, "_instance": inst, "_domain": "", "_cluster": cl,
            "nodeType": if ct.is_empty() { "Node".to_string() } else { format!("{ct} cluster node") }, "fqdn": "", "ipAddress": "", "version": "", "size": size,
            "status": collection_status(r), "_health": health_of(Some(r)), "_source": "VCF Operations (Management Services adapter)"}));
    }
    // what Fleet Lifecycle already listed stays as it listed it
    let key = |v: &Value, k: &str| text(v.get(k)).to_lowercase();
    for x in rows {
        let dup = out.iter().any(|f| {
            ["fqdn", "ipAddress", "name"].iter().any(|k| {
                let a = key(&x, k);
                !a.is_empty() && (key(f, "fqdn") == a || key(f, "ipAddress") == a || key(f, "name") == a)
            })
        });
        if !dup {
            out.push(x);
        }
    }
    out
}

/// The address an adapter instance collects from (its host, URL, server or endpoint identifier).
fn adapter_target(a: &Value) -> String {
    let ids = a.pointer("/resourceKey/resourceIdentifiers").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let pick = ids.iter().find(|i| {
        let n = text(i.pointer("/identifierType/name")).to_lowercase();
        let v = text(i.get("value"));
        let addr = (v.contains('.') || v.contains(':')) && !v.contains(' ');
        addr && (n.contains("host") || n.contains("url") || n.contains("server") || n.contains("endpoint") || n.ends_with("vaip")) && !n.contains("monitor")
    });
    pick.map(|i| host_of(&text(i.get("value")))).unwrap_or_default()
}

/// VCF instance of an adapter instance (by the SDDC Manager it names).
fn adapter_instance(a: &Value, m: &Map) -> String {
    let uuid = [ident(a, "VCF_UUID"), ident(a, "SDDC_MANAGER_UUID"), ident(a, "SDDCManager_uuid")].into_iter().find(|x| !x.is_empty()).unwrap_or_default();
    let sddc = ident(a, "SDDCManager_Hostname").to_lowercase();
    if let Some(i) = m.instances.iter().find(|i| (!uuid.is_empty() && text(i.get("uuid")).eq_ignore_ascii_case(&uuid)) || (!sddc.is_empty() && text(i.get("sddc")) == sddc)) {
        return text(i.get("name"));
    }
    // the vCenter, NSX Manager or SDDC Manager it collects from
    let t = adapter_target(a);
    if t.is_empty() {
        return String::new();
    }
    m.instances
        .iter()
        .find(|i| text(i.get("sddc")) == t)
        .map(|i| text(i.get("name")))
        .or_else(|| m.domains.iter().find(|x| text(x.get("vc")) == t || text(x.get("nsx")) == t).map(|x| text(x.get("instance"))))
        .unwrap_or_default()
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
        for (k, what) in [("_groupCertExpiry", "SDDC group certificate"), ("_depotCertExpiry", "Software depot certificate")] {
            match expiry_state(ctx, ms_of(l, k), ctx.cert_warn_days) {
                "Expired" => add(text(i.get("name")), what, text(i.get("name")), "certificate expired".into()),
                "Expiring" => add(text(i.get("name")), what, text(i.get("name")), format!("certificate expires in {} days", ctx.days_to(ms_of(l, k)).unwrap_or(0))),
                _ => {}
            }
        }
    }
    for hst in &d.hosts {
        let name = ctx.host(&text(hst.pointer("/resourceKey/name")));
        let vc = host_of(&prop(hst, "summary|parentVcenter"));
        let inst = m.domains.iter().find(|x| !vc.is_empty() && text(x.get("vc")) == vc).map(|x| text(x.get("instance"))).unwrap_or_default();
        let cs = prop(hst, "runtime|connectionState");
        if !cs.is_empty() && cs != "connected" {
            add(name.clone(), "ESX host", inst.clone(), format!("connection state {cs}"));
        }
        if prop(hst, "runtime|maintenanceState") == "inMaintenance" {
            add(name.clone(), "ESX host", inst.clone(), "in maintenance mode".into());
        }
        let hc = text(hst.get("resourceHealth"));
        if ["RED", "ORANGE"].contains(&hc.as_str()) {
            add(name, "ESX host", inst, format!("health {} in VCF Operations", hc.to_lowercase()));
        }
    }
    for a in &d.monitored {
        let msg = text(a.get("messageFromAdapterInstance"));
        let name = text(a.pointer("/resourceKey/name"));
        let k = adapter_kind_of(a);
        let kind = d.kinds.get(&k).cloned().filter(|n| !n.is_empty()).unwrap_or(k);
        if !msg.is_empty() {
            add(name.clone(), "Adapter instance", adapter_instance(a, m), format!("{kind}: {msg}"));
        } else if let Some(lc) = ms_of(a, "lastCollected")
            && ctx.now_ms - lc > DAY_MS
        {
            add(name, "Adapter instance", adapter_instance(a, m), format!("{kind}: last collection {} days ago", (ctx.now_ms - lc) / DAY_MS));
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
        if text(c.get("_source")) == "Fleet Lifecycle" && !s.is_empty() && s != "Running" {
            add(text(c.get("_name")), "Component", text(c.get("_instance")), format!("status {s}"));
        }
        let hc = text(c.get("_health"));
        if text(c.get("componentType")) != "HostSystem" && ["RED", "ORANGE", "YELLOW"].contains(&hc.as_str()) {
            add(text(c.get("_name")), "Component", text(c.get("_instance")), format!("health {} in VCF Operations ({})", hc.to_lowercase(), text(c.get("fqdn"))));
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

    /// A fleet as VCF Operations 9.1 describes it when Fleet Lifecycle does not answer (shapes
    /// from a real system): VCF integration, Infrastructure Health, Management Services, vCenter
    /// adapter hosts.
    #[test]
    fn fleet_from_vcf_operations() {
        let id = |n: &str, v: &str| json!({"identifierType": {"name": n, "dataType": "STRING"}, "value": v});
        let p = |n: &str, v: &str| json!({"name": n, "value": v});
        let res = |kind: &str, ak: &str, name: &str, ids: Vec<Value>, props: Vec<Value>, adapter: &str, rid: &str| json!({"identifier": rid, "resourceKey": {"name": name, "adapterKindKey": ak, "resourceKindKey": kind, "resourceIdentifiers": ids}, "resourceHealth": "GREEN", "resourceStatusStates": [{"adapterInstanceId": adapter, "resourceStatus": "DATA_RECEIVING"}], "_props": props});
        let mut d = Data::default();
        let now = 1_800_000_000_000i64;
        d.kinds = [("VcfAdapter", "VMware Cloud Foundation"), ("VMSP", "VCF Management Services Adapter"), ("NSXTAdapter", "NSX")].into_iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let vcf = json!({"id": "a-vcf", "resourceKey": {"name": "vcf01", "adapterKindKey": "VcfAdapter", "resourceIdentifiers": [id("SDDCManager_Hostname", "sddc01.example.local"), id("SDDCManager_uuid", "U1")]}, "lastCollected": now - 60_000});
        let vmsp = json!({"id": "a-vsp", "resourceKey": {"name": "vsp01.example.local", "adapterKindKey": "VMSP", "resourceIdentifiers": [id("VCF_UUID", "U1"), id("VMSP_API_HOST", "vsp01.example.local")]}, "messageFromAdapterInstance": "No route to host"});
        let nsx = json!({"id": "a-nsx", "resourceKey": {"name": "nsx01.example.local", "adapterKindKey": "NSXTAdapter", "resourceIdentifiers": [id("NSXTHOST", "nsx01.example.local"), id("NSX_VERSION", "9.1.1.0.2")]}});
        d.adapters = vec![vcf.clone()];
        d.monitored = vec![vcf, vmsp, nsx];
        d.domains = vec![json!({"integration": "a-vcf", "integrationName": "vcf01", "domainId": "api-1", "vcUrl": "vc01.example.local", "state": "Configured"})];
        d.inventory = vec![
            res("VcfAdapterInstance", "VcfAdapter", "vcf01", vec![id("SDDCManager_Hostname", "sddc01.example.local")], vec![p("configuration|VCF_Version", "9.1.1.0.1")], "a-vcf", "r1"),
            res("VCFDomain", "VcfAdapter", "m01", vec![id("SDDCManager_Hostname", "sddc01.example.local"), id("Type", "MANAGEMENT"), id("VcfDomainId", "D1"), id("VcUrl", "vc01.example.local"), id("NsxUrl", "nsx01.example.local")], vec![p("configuration|VCVersion", "9.1.1.0.3"), p("configuration|DomainState", "ACTIVE")], "a-vcf", "r2"),
            res("VCF_DEPLOYMENT", "VMWARE_INFRA_HEALTH", "sddc01.example.local", vec![id("VCF_DEPLOYMENT_URL", "sddc01.example.local")], vec![], "a-ih", "r3"),
            res("VC_APP", "VMWARE_INFRA_HEALTH", "vCenter-vc01", vec![id("VC_APP_URL", "vc01.example.local")], vec![p("APPLICATION|VERSION", "9.1.1.0.3")], "a-ih", "r4"),
            res("NSX_T_APP", "VMWARE_INFRA_HEALTH", "NSX-nsx01", vec![id("NSX_T_APP_URL", "nsx01.example.local")], vec![], "a-ih", "r5"),
            res("VMSP_CLUSTER", "VMSP", "vsp01.example.local", vec![], vec![p("summary|clusterType", "Management"), p("CertificateSummaryPropGroup:Primary|EndDate", "Sat Jun 17 01:29:43 GMT+03:00 2028")], "a-vsp", "r6"),
            res("vsp", "VMSP", "vsp", vec![], vec![p("summary|clusterType", "Management")], "a-vsp", "r7"),
            res("vcf-fleet-lcm", "VMSP", "vcf-fleet-lcm", vec![], vec![], "a-vsp", "r8"),
        ];
        d.vmsp_children.insert("r8".into(), vec![json!({"resourceKey": {"name": "vcf-fleet-build-service"}}), json!({"resourceKey": {"name": "vcf-fleet-lcm-db"}})]);
        d.services = vec![json!({"type": "VCF_FLEET_LCM", "name": "VCF Fleet LCM", "address": "fleet.example.local", "version": "9.1.1.0.4"}), json!({"type": "VCF_VSP", "address": "vsp01.example.local", "version": "9.1.1.0.5"})];
        d.hosts = ["esx01.example.local", "esx02.example.local"].iter().map(|h| res("HostSystem", "VMWARE", h, vec![], vec![p("summary|parentVcenter", "vc01.example.local"), p("summary|parentCluster", "c01"), p("summary|version_4d", "9.1.1.1.6"), p("runtime|connectionState", "connected")], "a-vc", h)).collect();
        d.certificates = vec![json!({"appliance": "VCENTER", "applianceFqdn": "vc01.example.local", "daysToExpire": 400, "domainId": "D1"})];
        let anon = crate::anon::Anon::new(b"0123456789abcdef0123456789abcdef", false);
        let ctx = Ctx { anon: Some(&anon), server: "ops.example.local:443".into(), version: "9.1.1.0".into(), cert_warn_days: 30, password_warn_days: 14, now_ms: now };
        assert_eq!(instance_keys(&d), vec!["sddc01.example.local".to_string()]);
        let b = build(&d, &ctx);
        for s in &b {
            for r in &s.rows {
                assert_eq!(r.len(), s.headers.len(), "{}", s.name);
            }
        }
        let sheet = |n: &str| b.iter().find(|s| s.name == n).unwrap();
        let cell = |s: &Built, row: usize, h: &str| s.rows[row][s.headers.iter().position(|x| x == h).unwrap_or_else(|| panic!("{h}"))].to_csv();
        let i = sheet("vcfopsInstance");
        assert_eq!(i.rows.len(), 1);
        assert_eq!(cell(i, 0, "VCF version"), "9.1.1.0.1");
        assert_eq!(cell(i, 0, "Management vCenter"), "vc01.example.local");
        assert_eq!(cell(i, 0, "VCF Services Runtime"), "vsp01.example.local");
        let dm = sheet("vcfopsDomain");
        assert_eq!((cell(dm, 0, "Domain"), cell(dm, 0, "Type"), cell(dm, 0, "vCenter version"), cell(dm, 0, "State in VCF Operations")), ("m01".into(), "Management".into(), "9.1.1.0.3".into(), "Configured".into()));
        assert_eq!((cell(dm, 0, "ESX hosts"), cell(dm, 0, "Clusters"), cell(dm, 0, "Certificates")), ("2".into(), "c01".into(), "1".into()));
        let c = sheet("vcfopsComponent");
        let row = |name: &str| (0..c.rows.len()).find(|&r| cell(c, r, "Component") == name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(cell(c, row("vCenter"), "Version"), "9.1.1.0.3");
        assert_eq!(cell(c, row("vCenter"), "Domain"), "m01");
        assert_eq!(cell(c, row("NSX Manager"), "Version"), "9.1.1.0.2", "from the NSX adapter");
        let esx = row("ESX");
        assert!(cell(c, esx, "FQDN").starts_with("esx-"), "ESX anonymized");
        assert_eq!((cell(c, esx, "Cluster"), cell(c, esx, "Version")), ("c01".into(), "9.1.1.1.6".into()));
        let m = sheet("vcfopsMgmtService");
        let srow = |name: &str| (0..m.rows.len()).find(|&r| cell(m, r, "Service") == name).unwrap_or_else(|| panic!("{name}"));
        let f = srow("Fleet Lifecycle");
        assert_eq!((cell(m, f, "Scope"), cell(m, f, "Version"), cell(m, f, "Registered in VCF Operations")), ("Fleet".into(), "9.1.1.0.4".into(), "Yes".into()));
        assert_eq!(cell(m, f, "Parts"), "vcf-fleet-build-service, vcf-fleet-lcm-db");
        let v = srow("VCF Services Runtime");
        assert_eq!((cell(m, v, "Instance"), cell(m, v, "Version"), cell(m, v, "Cluster type")), ("vcf01".into(), "9.1.1.0.5".into(), "Management".into()));
        assert!(cell(m, v, "Certificate expires").starts_with("2028"), "runtime certificate from the cluster");
        let a = sheet("vcfopsAdapterInstance");
        assert_eq!(a.rows.len(), 3);
        let h = sheet("vcfopsHealth");
        assert!((0..h.rows.len()).any(|r| cell(h, r, "Message").contains("No route to host")));

        // component nodes VCF Operations knows (Fleet Lifecycle gave none)
        d.monitored.push(json!({"id": "a-avi", "resourceKey": {"name": "avi01", "adapterKindKey": "AviAdapter", "resourceIdentifiers": [id("Avi_Hostname", "avi01.example.local"), id("NSXTHOST", "nsx01.example.local"), id("SDDCManager_Hostname", "sddc01.example.local")]}}));
        d.nodes = vec![
            res("vC-Ops-Cluster", "vCenter Operations Adapter", "VCF Operations Cluster-ops", vec![], vec![p("ClusterState", "ONLINE")], "a-ops", "n1"),
            res("vC-Ops-Node", "vCenter Operations Adapter", "VCF Operations Node-ops", vec![id("NODEHOST", "ops.example.local")], vec![p("build_number", "9.1.1.0.7"), p("config|numOfvCpus", "8.0")], "a-ops", "n2"),
            res("Cloud-Proxy", "vCenter Operations Adapter", "VCF Operations Cloud Proxy-cp1", vec![id("NODEHOST", "10.0.0.17")], vec![p("build_number", "9.1.1.0.8")], "a-ops", "n3"),
            res("ManagementCluster", "NSXTAdapter", "Manager Cluster [nsx01.example.local]", vec![id("MANAGEMENT_CLUSTER_UUID", "MC1"), id("NSXTHOST", "nsx01.example.local")], vec![], "a-nsx", "n4"),
            res("ManagementNode", "NSXTAdapter", "nsx01a.example.local", vec![id("ID", "10.0.0.11"), id("MANAGEMENT_CLUSTER_UUID", "MC1")], vec![p("FQDN", "nsx01a.example.local"), p("ManagementIP", "10.0.0.11"), p("NSXTManagerNodeVersion", "9.1.1.0.9"), p("FormFactor", "LARGE"), p("ConnectivityStatus|ManagerConnectivityProperty", "CONNECTED"), p("HasVipAssigned", "true")], "a-nsx", "n5"),
            res("ControllerCluster", "AviAdapter", "avi01", vec![id("AVI_CLUSTER_UUID", "AC1"), id("Avi_Hostname", "avi01.example.local")], vec![p("Configuration|AviVersion", "32.1.3"), p("Status|ClusterState", "CLUSTER_UP_NO_HA")], "a-avi", "n6"),
            res("AviControllerNode", "AviAdapter", "10.0.0.12", vec![id("AVI_CLUSTER_UUID", "AC1"), id("Avi_Hostname", "avi01.example.local"), id("AVI_NODE_IP", "10.0.0.12")], vec![p("Configuration|NodeRole", "CLUSTER_LEADER"), p("Status|NodeStatus", "CLUSTER_ACTIVE"), p("Configuration|AviNodeVersion", "32.1.3")], "a-avi", "n7"),
        ];
        d.inventory.push(res("ARIA_OPS_APP", "VMWARE_INFRA_HEALTH", "Operations-https://localhost/suite-api", vec![id("VROPS_HOST", "https://localhost/suite-api")], vec![], "a-ih", "n10"));
        d.inventory.push(res("vmsp-platform-node", "VMSP", "vsp01-aaaa", vec![id("clusterIdentifier", "vsp01.example.local"), id("nodeUUID", "")], vec![], "a-vsp", "n8"));
        d.inventory.push(res("vmsp-platform-node", "VMSP", "vsp01-aaaa", vec![id("clusterIdentifier", "vsp01.example.local"), id("nodeUUID", "42")], vec![p("cpu|cpu_capacity", "12.0"), p("memory|mem_capacity", "24576.0"), p("summary|clusterType", "Management")], "a-vsp", "n9"));
        let b = build(&d, &ctx);
        let n = b.iter().find(|s| s.name == "vcfopsComponentNode").unwrap();
        for r in &n.rows {
            assert_eq!(r.len(), n.headers.len());
        }
        assert_eq!(n.rows.len(), 5, "the stale runtime node copy gives way");
        let nrow = |name: &str| (0..n.rows.len()).find(|&r| cell(n, r, "Node") == name).unwrap_or_else(|| panic!("{name}"));
        let o = nrow("VCF Operations Node-ops");
        assert_eq!((cell(n, o, "Component"), cell(n, o, "FQDN"), cell(n, o, "Version"), cell(n, o, "Size"), cell(n, o, "Cluster")), ("VCF Operations".into(), "ops.example.local".into(), "9.1.1.0.7".into(), "8 vCPU".into(), "VCF Operations Cluster-ops".into()));
        let cp = nrow("VCF Operations Cloud Proxy-cp1");
        assert_eq!((cell(n, cp, "Node type"), cell(n, cp, "FQDN"), cell(n, cp, "IP address")), ("Cloud proxy".into(), "".into(), "10.0.0.17".into()));
        let x = nrow("nsx01a.example.local");
        assert_eq!((cell(n, x, "Instance"), cell(n, x, "Domain"), cell(n, x, "Cluster"), cell(n, x, "Node type")), ("vcf01".into(), "m01".into(), "nsx01.example.local".into(), "Manager node, holds the VIP".into()));
        assert_eq!((cell(n, x, "IP address"), cell(n, x, "Size"), cell(n, x, "Status"), cell(n, x, "Source")), ("10.0.0.11".into(), "Large".into(), "Connected".into(), "VCF Operations (NSX adapter)".into()));
        let av = nrow("10.0.0.12");
        assert_eq!((cell(n, av, "Component"), cell(n, av, "Instance"), cell(n, av, "Node type"), cell(n, av, "IP address"), cell(n, av, "Status")), ("Avi Load Balancer".into(), "vcf01".into(), "Controller, leader".into(), "10.0.0.12".into(), "Cluster active".into()));
        let rt = nrow("vsp01-aaaa");
        assert_eq!((cell(n, rt, "Instance"), cell(n, rt, "Node type"), cell(n, rt, "Size")), ("vcf01".into(), "Management cluster node".into(), "12 vCPU, 24.0 GiB memory".into()));
        let c = b.iter().find(|s| s.name == "vcfopsComponent").unwrap();
        let crow = |name: &str| (0..c.rows.len()).find(|&r| cell(c, r, "Component") == name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(cell(c, crow("NSX Manager"), "Nodes"), "1");
        assert_eq!(cell(c, crow("vCenter"), "Nodes"), "", "unknown, not 0");
        assert_eq!(cell(c, crow("VCF Operations"), "Nodes"), "2");
        assert_eq!(cell(c, crow("VCF Services Runtime"), "Nodes"), "1");
        let al = crow("Avi Load Balancer");
        assert_eq!((cell(c, al, "Version"), cell(c, al, "Instance"), cell(c, al, "Domain"), cell(c, al, "Status"), cell(c, al, "Nodes")), ("32.1.3".into(), "vcf01".into(), "m01".into(), "Cluster up no ha".into(), "1".into()));
        let s = b.iter().find(|s| s.name == "vcfopsSite").unwrap();
        assert_eq!((cell(s, 0, "Fleet components"), cell(s, 0, "Component nodes")), ("2".into(), "5".into()));
    }

    #[test]
    fn error_messages() {
        let lcm = br#"{"code":"X","message":{"defaultMessage":"Unexpected exception occurred while querying components."},"detail":"Unexpected exception occurred while querying components. Cause: Connection refused"}"#;
        assert_eq!(super::super::err_message_for_test(lcm), "Unexpected exception occurred while querying components. Cause: Connection refused");
        let lcm2 = br#"{"message":{"defaultMessage":"Internal Server Error for service x."},"detail":"Could not open JPA EntityManager"}"#;
        assert_eq!(super::super::err_message_for_test(lcm2), "Internal Server Error for service x. (Could not open JPA EntityManager)");
        assert_eq!(super::super::err_message_for_test(br#"{"message":"Request Validation Failed","httpStatusCode":400}"#), "Request Validation Failed");
        assert_eq!(java_date_ms("Sat Jun 17 01:29:43 GMT+03:00 2028"), Some(1_844_807_383_000));
    }
}
