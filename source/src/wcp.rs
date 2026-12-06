//! Supervisors, vSphere Namespaces, Supervisor Services, VM classes and zones, plus the NSX
//! projects, VPCs, subnets, VPC connectivity profiles and IP blocks that vCenter shows.
//!
//! Everything is read from vCenter's own vSphere Automation REST API; the collector never
//! signs in to a Supervisor. An API this vCenter does not have is skipped quietly; an API the
//! account may not read becomes one warning.

use crate::anon::Anon;
use crate::cell::Cell;
use crate::health::Health;
use crate::hostrows::Rows;
use crate::inv::{sort_key, Inv};
use crate::log::Log;
use crate::rest::{urlenc, Got, Rest};
use crate::vim::api_at_least;
use futures::stream::{self, StreamExt};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::IpAddr;
use std::sync::Mutex;

const NM: &str = "/api/vcenter/namespace-management";
const PAR: usize = 8;

#[derive(Default)]
pub struct Wcp {
    pub clusters: Vec<Value>,
    pub cluster_info: HashMap<String, Value>,
    pub cluster_sw: HashMap<String, Value>,
    pub cluster_nets: HashMap<String, Vec<Value>>,
    /// (supervisor id, summary info); empty before vSphere 8.0 U1, where each cluster is its own Supervisor.
    pub supervisors: Vec<(String, Value)>,
    pub topology: HashMap<String, Vec<Value>>,
    pub installed: HashMap<String, Vec<Value>>,
    pub services: Vec<Value>,
    pub service_info: HashMap<String, Value>,
    pub service_versions: HashMap<String, Vec<Value>>,
    pub namespaces: Vec<Value>,
    pub ns_info: HashMap<String, Value>,
    pub vm_classes: Vec<Value>,
    pub zones: Vec<Value>,
    pub zone_clusters: HashMap<String, Vec<String>>,
    pub policies: HashMap<String, String>,
    pub libraries: HashMap<String, String>,
    pub nsx_projects: Vec<Value>,
    pub nsx_vpcs: HashMap<String, Vec<Value>>,
    pub nsx_profiles: HashMap<String, Vec<Value>>,
    pub net_projects: Vec<Value>,
    pub net_vpcs: HashMap<String, Vec<Value>>,
    pub net_subnets: HashMap<(String, String), Vec<Value>>,
    pub warnings: Vec<String>,
}

impl Wcp {
    pub fn counts(&self) -> String {
        let vpcs: usize = self.nsx_vpcs.values().map(|v| v.len()).sum::<usize>().max(self.net_vpcs.values().map(|v| v.len()).sum());
        format!(
            "{} Supervisors, {} namespaces, {} Supervisor Services, {} VM classes, {} zones, {} NSX projects, {} VPCs",
            self.supervisor_ids().len(),
            self.namespaces.len(),
            self.services.len(),
            self.vm_classes.len(),
            self.zones.len(),
            self.nsx_projects.len().max(self.net_projects.len()),
            vpcs
        )
    }

    /// Supervisor id -> member cluster ids, in a stable order.
    fn supervisor_ids(&self) -> Vec<(String, Vec<String>)> {
        let mut out: Vec<(String, Vec<String>)> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for (id, _) in &self.supervisors {
            let mut cl: Vec<String> = Vec::new();
            for z in self.topology.get(id).map(|v| v.as_slice()).unwrap_or(&[]) {
                for c in strs(z.get("clusters")) {
                    if !cl.contains(&c) {
                        cl.push(c);
                    }
                }
            }
            if cl.is_empty() && self.clusters.iter().any(|c| s(c, "cluster") == *id) {
                cl.push(id.clone());
            }
            seen.extend(cl.iter().cloned());
            out.push((id.clone(), cl));
        }
        for c in &self.clusters {
            let id = s(c, "cluster");
            if !id.is_empty() && !seen.contains(&id) {
                seen.insert(id.clone());
                out.push((id.clone(), vec![id]));
            }
        }
        out
    }
}

// ---------------------------------------------------------------- fetch

struct Ctx<'a> {
    api: &'a Rest,
    log: &'a Log,
    denied: Mutex<BTreeSet<String>>,
    failed: Mutex<BTreeMap<String, String>>,
}

impl Ctx<'_> {
    async fn get(&self, what: &str, path: impl Into<String>) -> Option<Value> {
        let path: String = path.into();
        let path = path.as_str();
        match self.api.try_get(path).await {
            Got::Ok(v) => Some(v),
            Got::Missing => {
                self.log.debug(format!("{what}: {path} is not available on this vCenter"));
                None
            }
            Got::Denied(st) => {
                self.log.debug(format!("{what}: {path} -> HTTP {st}"));
                self.denied.lock().unwrap().insert(what.to_string());
                None
            }
            Got::Failed(e) => {
                self.log.debug(format!("{what}: {path} -> {e}"));
                self.failed.lock().unwrap().entry(what.to_string()).or_insert(e);
                None
            }
        }
    }
}

/// Runs `f` over `items` with a few requests in flight, keeping the results that answered.
async fn each<T, F, Fut, R>(items: Vec<T>, f: F) -> Vec<R>
where
    F: Fn(T) -> Fut,
    Fut: std::future::Future<Output = Option<R>>,
{
    stream::iter(items).map(f).buffer_unordered(PAR).filter_map(|x| async move { x }).collect().await
}

pub async fn fetch(api: &Rest, api_version: &str, log: &Log) -> Wcp {
    let mut w = Wcp::default();
    if api.legacy || !api_at_least(api_version, "7.0") {
        log.debug("Supervisor/VPC: vSphere API older than 7.0, nothing to read");
        return w;
    }
    let c = Ctx { api, log, denied: Mutex::new(BTreeSet::new()), failed: Mutex::new(BTreeMap::new()) };
    let v8 = api_at_least(api_version, "8.0.0.1");
    let v9 = api_at_least(api_version, "9.0");
    let c = &c;

    // 1. The lists.
    let (clusters, sups, svcs, nss, classes, zones, nsx, netp) = futures::join!(
        c.get("Supervisor clusters", format!("{NM}/clusters")),
        async {
            if v8 {
                c.get("Supervisors", format!("{NM}/supervisors/summaries")).await
            } else {
                None
            }
        },
        c.get("Supervisor Services", format!("{NM}/supervisor-services")),
        async {
            if v8
                && let Some(v) = c.get("vSphere Namespaces", "/api/vcenter/namespaces/instances/v2").await
            {
                return Some((v, true));
            }
            c.get("vSphere Namespaces", "/api/vcenter/namespaces/instances").await.map(|v| (v, false))
        },
        c.get("VM classes", format!("{NM}/virtual-machine-classes")),
        async {
            if v8 {
                c.get("Zones", "/api/vcenter/consumption-domains/zones").await
            } else {
                None
            }
        },
        async {
            if v9 {
                c.get("NSX projects", format!("{NM}/networks/nsx/projects")).await
            } else {
                None
            }
        },
        async {
            if v9 {
                c.get("VPCs", "/api/vcenter/network/projects").await
            } else {
                None
            }
        },
    );
    w.clusters = list(clusters.as_ref(), "clusters");
    w.supervisors = list(sups.as_ref(), "items")
        .into_iter()
        .filter_map(|i| {
            let id = s(&i, "supervisor");
            (!id.is_empty()).then(|| (id, i.get("info").cloned().unwrap_or(Value::Null)))
        })
        .collect();
    w.services = list(svcs.as_ref(), "supervisor_services");
    let v2 = nss.as_ref().map(|x| x.1).unwrap_or(false);
    w.namespaces = list(nss.as_ref().map(|x| &x.0), "namespaces");
    w.vm_classes = list(classes.as_ref(), "virtual_machine_classes");
    w.zones = list(zones.as_ref(), "items");
    w.nsx_projects = list(nsx.as_ref(), "projects");
    w.net_projects = list(netp.as_ref(), "projects");

    // 2. Details.
    let cluster_ids: Vec<String> = w.clusters.iter().map(|x| s(x, "cluster")).filter(|x| !x.is_empty()).collect();
    let sup_ids: Vec<String> = w.supervisors.iter().map(|x| x.0.clone()).collect();
    let svc_ids: Vec<String> = w.services.iter().map(|x| s(x, "supervisor_service")).filter(|x| !x.is_empty()).collect();
    let ns_ids: Vec<String> = w.namespaces.iter().map(|x| s(x, "namespace")).filter(|x| !x.is_empty()).collect();
    let zone_ids: Vec<String> = w.zones.iter().map(|x| s(x, "zone")).filter(|x| !x.is_empty()).collect();
    let nsx_ids: Vec<String> = w.nsx_projects.iter().map(|x| s(x, "project")).filter(|x| !x.is_empty()).collect();
    let net_ids: Vec<String> = w.net_projects.iter().map(|x| ident(x, "project").0).filter(|x| !x.is_empty()).collect();

    let (cinfo, csw, cnets, topo, inst, sinfo, svers, nsinfo, zcl, nvpcs, nprof, netv) = futures::join!(
        each(cluster_ids.clone(), |id| async move { c.get("Supervisor configuration", format!("{NM}/clusters/{}", urlenc(&id))).await.map(|v| (id, v)) }),
        each(cluster_ids.clone(), |id| async move { c.get("Supervisor versions", format!("{NM}/software/clusters/{}", urlenc(&id))).await.map(|v| (id, v)) }),
        each(cluster_ids.clone(), |id| async move {
            c.get("Supervisor workload networks", format!("{NM}/clusters/{}/networks", urlenc(&id))).await.map(|v| (id, list(Some(&v), "networks")))
        }),
        each(sup_ids.clone(), |id| async move {
            c.get("Supervisor topology", format!("{NM}/supervisors/{}/topology", urlenc(&id))).await.map(|v| (id, list(Some(&v), "items")))
        }),
        each(if sup_ids.is_empty() { cluster_ids.clone() } else { sup_ids.clone() }, |id| {
            let by_cluster = sup_ids.is_empty();
            async move {
                let v = if by_cluster {
                    c.get("Supervisor Services", format!("{NM}/clusters/{}/supervisor-services", urlenc(&id))).await
                } else {
                    match c.get("Supervisor Services", format!("{NM}/supervisors/{}/supervisor-services", urlenc(&id))).await {
                        Some(v) => Some(v),
                        None => c.get("Supervisor Services", format!("{NM}/clusters/{}/supervisor-services", urlenc(&id))).await,
                    }
                };
                v.map(|v| (id, list(Some(&v), "supervisor_services")))
            }
        }),
        each(svc_ids.clone(), |id| async move { c.get("Supervisor Services", format!("{NM}/supervisor-services/{}", urlenc(&id))).await.map(|v| (id, v)) }),
        each(svc_ids.clone(), |id| async move {
            c.get("Supervisor Services", format!("{NM}/supervisor-services/{}/versions", urlenc(&id))).await.map(|v| (id, list(Some(&v), "versions")))
        }),
        each(ns_ids.clone(), |id| async move {
            let p = if v2 { "/api/vcenter/namespaces/instances/v2" } else { "/api/vcenter/namespaces/instances" };
            c.get("vSphere Namespaces", format!("{p}/{}", urlenc(&id))).await.map(|v| (id, v))
        }),
        each(zone_ids.clone(), |id| async move {
            c.get("Zones", format!("/api/vcenter/consumption-domains/zones/cluster/{}/associations", urlenc(&id))).await.map(|v| (id, strs(Some(&v))))
        }),
        each(nsx_ids.clone(), |id| async move {
            c.get("NSX projects", format!("{NM}/networks/nsx/projects/{}/vpcs", urlenc(&id))).await.map(|v| (id, list(Some(&v), "vpcs")))
        }),
        each(nsx_ids.clone(), |id| async move {
            c.get("VPC connectivity profiles", format!("{NM}/networks/nsx/projects/{}/vpc-connectivity-profiles", urlenc(&id)))
                .await
                .map(|v| (id, list(Some(&v), "profiles")))
        }),
        each(net_ids.clone(), |id| async move {
            c.get("VPCs", format!("/api/vcenter/network/projects/{}/vpcs", urlenc(&id))).await.map(|v| (id, list(Some(&v), "vpcs")))
        }),
    );
    w.cluster_info = cinfo.into_iter().filter(|x| x.1.is_object()).collect();
    w.cluster_sw = csw.into_iter().filter(|x| x.1.is_object()).collect();
    w.cluster_nets = cnets.into_iter().collect();
    w.topology = topo.into_iter().collect();
    w.installed = inst.into_iter().collect();
    w.service_info = sinfo.into_iter().filter(|x| x.1.is_object()).collect();
    w.service_versions = svers.into_iter().collect();
    w.ns_info = nsinfo.into_iter().filter(|x| x.1.is_object()).collect();
    w.zone_clusters = zcl.into_iter().collect();
    w.nsx_vpcs = nvpcs.into_iter().collect();
    w.nsx_profiles = nprof.into_iter().collect();
    w.net_vpcs = netv.into_iter().collect();

    // 3. Subnets, storage policy and content library names.
    let vpc_keys: Vec<(String, String)> =
        w.net_vpcs.iter().flat_map(|(p, vs)| vs.iter().map(move |v| (p.clone(), ident(v, "vpc").0))).filter(|x| !x.1.is_empty()).collect();
    let libs: Vec<String> = w.library_ids().into_iter().collect();
    let want_policies = !w.policy_ids().is_empty();
    let (subs, pols, libnames) = futures::join!(
        each(vpc_keys, |(p, v)| async move {
            c.get("VPC subnets", format!("/api/vcenter/network/projects/{}/vpcs/{}/subnets", urlenc(&p), urlenc(&v)))
                .await
                .map(|x| ((p, v), list(Some(&x), "subnets")))
        }),
        async {
            if want_policies {
                c.get("Storage policies", "/api/vcenter/storage/policies").await
            } else {
                None
            }
        },
        each(libs, |id| async move {
            let v = c.get("Content libraries", format!("/api/content/library/{}", urlenc(&id))).await?;
            let n = s(&v, "name");
            (!n.is_empty()).then_some((id, n))
        }),
    );
    w.net_subnets = subs.into_iter().collect();
    w.policies = list(pols.as_ref(), "items")
        .iter()
        .map(|p| (s(p, "policy"), s(p, "name")))
        .filter(|x| !x.0.is_empty() && !x.1.is_empty())
        .collect();
    w.libraries = libnames.into_iter().collect();

    let denied = c.denied.lock().unwrap().clone();
    if !denied.is_empty() {
        w.warnings.push(format!(
            "the account may not read: {} (HTTP 403; grant System.Read on vCenter and its children)",
            denied.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    for (what, e) in c.failed.lock().unwrap().iter() {
        w.warnings.push(format!("{what} could not be read: {e}"));
    }
    w
}

impl Wcp {
    fn policy_ids(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for i in self.cluster_info.values() {
            for k in ["master_storage_policy", "ephemeral_storage_policy"] {
                out.insert(s(i, k));
            }
            out.insert(s(i.get("image_storage").unwrap_or(&Value::Null), "storage_policy"));
        }
        for n in self.ns_info.values() {
            for sp in arr(n.get("storage_specs")) {
                out.insert(s(sp, "policy"));
            }
        }
        out.remove("");
        out
    }

    fn library_ids(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for i in self.cluster_info.values() {
            out.insert(s(i, "default_kubernetes_service_content_library"));
            for l in arr(i.get("content_libraries")) {
                out.insert(s(l, "content_library"));
            }
        }
        for n in self.ns_info.values() {
            for l in arr(n.get("content_libraries")) {
                out.insert(s(l, "content_library"));
            }
            out.extend(strs(n.pointer("/vm_service_spec/content_libraries")));
        }
        out.remove("");
        out
    }
}

// ---------------------------------------------------------------- JSON helpers

fn arr(v: Option<&Value>) -> &[Value] {
    v.and_then(|x| x.as_array()).map(|a| a.as_slice()).unwrap_or(&[])
}

/// A list answer: a bare array, or the array under `key` / "items", or the only array field.
fn list(v: Option<&Value>, key: &str) -> Vec<Value> {
    let Some(v) = v else { return Vec::new() };
    if let Some(a) = v.as_array() {
        return a.clone();
    }
    if let Some(o) = v.as_object() {
        for k in [key, "items"] {
            if let Some(a) = o.get(k).and_then(|x| x.as_array()) {
                return a.clone();
            }
        }
        let arrays: Vec<&Vec<Value>> = o.values().filter_map(|x| x.as_array()).collect();
        if arrays.len() == 1 {
            return arrays[0].clone();
        }
    }
    Vec::new()
}

/// A string field (numbers and booleans are written as text).
fn s(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(x)) => x.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn sp(v: Option<&Value>, key: &str) -> String {
    v.map(|x| s(x, key)).unwrap_or_default()
}

fn strs(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|x| match x {
                Value::String(s) => Some(s.clone()),
                Value::Object(_) => ["cluster", "id", "name"].iter().map(|k| s(x, k)).find(|s| !s.is_empty()),
                _ => None,
            })
            .collect(),
        Some(Value::Object(o)) => o.values().find(|x| x.is_array()).map(|x| strs(Some(x))).unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn num(v: Option<&Value>, key: &str) -> Option<i64> {
    let x = v?.get(key)?;
    x.as_i64().or_else(|| x.as_f64().map(|f| f.round() as i64)).or_else(|| x.as_str().and_then(|s| s.parse().ok()))
}

fn boolean(v: Option<&Value>, key: &str) -> Option<bool> {
    v?.get(key)?.as_bool()
}

/// `{id, name, external_id}` objects of the vCenter network API (or a plain string id).
fn ident(v: &Value, key: &str) -> (String, String, String) {
    match v.get(key) {
        Some(Value::String(x)) => (x.clone(), String::new(), String::new()),
        Some(o @ Value::Object(_)) => (s(o, "id"), s(o, "name"), s(o, "external_id")),
        _ => (String::new(), String::new(), String::new()),
    }
}

fn join(v: impl IntoIterator<Item = String>) -> String {
    v.into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ")
}

fn cidr(v: &Value) -> String {
    match v {
        Value::String(x) => x.clone(),
        _ => {
            let a = s(v, "address");
            let p = s(v, "prefix");
            if a.is_empty() {
                String::new()
            } else if p.is_empty() {
                a
            } else {
                format!("{a}/{p}")
            }
        }
    }
}

fn cidrs(v: Option<&Value>) -> String {
    join(arr(v).iter().map(cidr))
}

/// `{address, count}` as `first-last` (or `address +count` when the end cannot be worked out).
fn range(v: &Value) -> String {
    let a = s(v, "address");
    if a.is_empty() {
        return s(v, "ip_range");
    }
    let n = num(Some(v), "count").unwrap_or(0);
    if n <= 1 {
        return a;
    }
    match a.parse::<IpAddr>() {
        Ok(IpAddr::V4(x)) => {
            let end = u32::from(x).checked_add((n - 1) as u32).map(std::net::Ipv4Addr::from);
            end.map(|e| format!("{a}-{e}")).unwrap_or_else(|| format!("{a} +{n}"))
        }
        Ok(IpAddr::V6(x)) => {
            let end = u128::from(x).checked_add((n - 1) as u128).map(std::net::Ipv6Addr::from);
            end.map(|e| format!("{a}-{e}")).unwrap_or_else(|| format!("{a} +{n}"))
        }
        Err(_) => format!("{a} +{n}"),
    }
}

fn ranges(v: Option<&Value>) -> String {
    join(arr(v).iter().map(range))
}

/// Localized message text.
fn text(v: Option<&Value>) -> String {
    let Some(v) = v else { return String::new() };
    for k in ["localized", "default_message"] {
        let t = s(v, k);
        if !t.is_empty() {
            return t;
        }
    }
    String::new()
}

/// "SEVERITY: message" for each message, plus the conditions that are not met.
fn messages(v: &Value) -> String {
    let mut out: Vec<String> = Vec::new();
    for key in ["messages", "kubernetes_status_messages"] {
        for m in arr(v.get(key)) {
            let t = text(m.get("details"));
            if t.is_empty() {
                continue;
            }
            let sev = s(m, "severity");
            let line = if sev.is_empty() { t } else { format!("{sev}: {t}") };
            if !out.contains(&line) {
                out.push(line);
            }
        }
    }
    for c in arr(v.get("conditions")) {
        let st = s(c, "status");
        if st.eq_ignore_ascii_case("true") || st.is_empty() {
            continue;
        }
        let mut line = format!("{} {}", s(c, "type"), st.to_lowercase());
        let r = s(c, "reason");
        if !r.is_empty() {
            line.push_str(&format!(" ({r})"));
        }
        out.push(line);
    }
    out.join("; ")
}

// ---------------------------------------------------------------- rows

pub struct WcpRows {
    pub supervisor: Rows,
    pub network: Rows,
    pub service: Rows,
    pub namespace: Rows,
    pub vm_class: Rows,
    pub zone: Rows,
    pub project: Rows,
    pub vpc: Rows,
    pub subnet: Rows,
    pub profile: Rows,
    pub ip_block: Rows,
}

struct Names<'a> {
    inv: &'a Inv,
    w: &'a Wcp,
    anon: Option<&'a Anon>,
}

impl Names<'_> {
    fn cluster(&self, id: &str) -> String {
        if let Some(c) = self.w.clusters.iter().find(|c| s(c, "cluster") == id) {
            let n = s(c, "cluster_name");
            if !n.is_empty() {
                return n;
            }
        }
        if self.inv.ents.contains_key(id) {
            return self.inv.name(id);
        }
        id.to_string()
    }
    fn network(&self, id: &str) -> String {
        self.inv.networks.get(id).cloned().unwrap_or_else(|| id.to_string())
    }
    fn dvs(&self, uuid: &str) -> String {
        match self.inv.dvs_by_uuid.get(uuid) {
            Some(i) => self.inv.name(&self.inv.dvs[*i].obj.id),
            None => uuid.to_string(),
        }
    }
    fn policy(&self, id: &str) -> String {
        self.w.policies.get(id).cloned().unwrap_or_else(|| id.to_string())
    }
    fn library(&self, id: &str) -> String {
        self.w.libraries.get(id).cloned().unwrap_or_else(|| id.to_string())
    }
    fn addr(&self, a: &str) -> String {
        match self.anon {
            Some(x) => x.endpoint(a),
            None => a.to_string(),
        }
    }
    fn ip(&self, a: &str) -> String {
        match self.anon {
            Some(x) => x.ip(a),
            None => a.to_string(),
        }
    }
    fn nsx_project(&self, id: &str) -> String {
        if id.is_empty() {
            return String::new();
        }
        for p in &self.w.nsx_projects {
            if s(p, "project") == id || s(p, "nsx_path") == id {
                return s(p, "name");
            }
        }
        for p in &self.w.net_projects {
            let (i, n, e) = ident(p, "project");
            if i == id || e == id {
                return n;
            }
        }
        id.to_string()
    }
    fn profile(&self, project: &str, id: &str) -> String {
        if id.is_empty() {
            return String::new();
        }
        let all = match self.w.nsx_profiles.get(project) {
            Some(p) => p.iter().collect::<Vec<_>>(),
            None => self.w.nsx_profiles.values().flatten().collect(),
        };
        all.into_iter().find(|p| s(p, "profile") == id || s(p, "nsx_path") == id).map(|p| s(p, "name")).unwrap_or_else(|| id.to_string())
    }
}

pub fn rows(w: &Wcp, inv: &Inv, anon: Option<&Anon>, health: &mut Health) -> WcpRows {
    let n = Names { inv, w, anon };
    let sdk = || [Cell::from(inv.server.clone()), Cell::from(inv.vc_uuid.clone())];
    let mut out = WcpRows {
        supervisor: Vec::new(),
        network: Vec::new(),
        service: Vec::new(),
        namespace: Vec::new(),
        vm_class: Vec::new(),
        zone: Vec::new(),
        project: Vec::new(),
        vpc: Vec::new(),
        subnet: Vec::new(),
        profile: Vec::new(),
        ip_block: Vec::new(),
    };

    // Which Supervisor each cluster belongs to, and its name.
    let sups = w.supervisor_ids();
    let mut sup_of_cluster: HashMap<String, String> = HashMap::new();
    let mut sup_name: HashMap<String, String> = HashMap::new();
    for (id, cls) in &sups {
        for c in cls {
            sup_of_cluster.insert(c.clone(), id.clone());
        }
        let name = w.supervisors.iter().find(|x| x.0 == *id).map(|x| sp(Some(&x.1), "name")).unwrap_or_default();
        let name = if name.is_empty() { cls.first().map(|c| n.cluster(c)).unwrap_or_else(|| id.clone()) } else { name };
        sup_name.insert(id.clone(), name);
    }
    let sname = |id: &str| sup_name.get(id).cloned().unwrap_or_else(|| id.to_string());

    // Namespaces per Supervisor.
    let ns_sup = |ns: &Value| -> String {
        let id = s(ns, "supervisor");
        if !id.is_empty() {
            return id;
        }
        let c = s(ns, "cluster");
        sup_of_cluster.get(&c).cloned().unwrap_or(c)
    };
    let mut ns_by_sup: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for ns in &w.namespaces {
        ns_by_sup.entry(ns_sup(ns)).or_default().push(s(ns, "namespace"));
    }

    // Services installed per Supervisor ("name version").
    let svc_name = |id: &str| -> String {
        w.services.iter().find(|x| s(x, "supervisor_service") == id).map(|x| s(x, "display_name")).filter(|x| !x.is_empty()).unwrap_or_else(|| id.to_string())
    };

    // ---- vSupervisor
    for (id, cls) in &sups {
        let summary = w.supervisors.iter().find(|x| x.0 == *id).map(|x| &x.1);
        let csum = cls.iter().find_map(|c| w.clusters.iter().find(|x| s(x, "cluster") == *c));
        let info = cls.iter().find_map(|c| w.cluster_info.get(c));
        let sw = cls.iter().find_map(|c| w.cluster_sw.get(c));
        let name = sname(id);
        let first = |k: &str| -> String {
            let a = sp(summary, k);
            if !a.is_empty() {
                return a;
            }
            let b = sp(csum, k);
            if !b.is_empty() {
                return b;
            }
            sp(info, k)
        };
        let config = first("config_status");
        let k8s = first("kubernetes_status");
        if !config.is_empty() && config != "RUNNING" {
            health.add(&name, format!("Supervisor configuration status is {config}."), "Supervisor");
        }
        if !k8s.is_empty() && k8s != "READY" {
            health.add(&name, format!("Supervisor Kubernetes status is {k8s}."), "Supervisor");
        }
        let mut zones: Vec<String> = w.topology.get(id).map(|t| t.iter().map(|z| s(z, "zone")).collect()).unwrap_or_default();
        if zones.is_empty() {
            for (z, zc) in &w.zone_clusters {
                if zc.iter().any(|c| cls.contains(c)) {
                    zones.push(z.clone());
                }
            }
        }
        let dcs: BTreeSet<String> = cls.iter().map(|c| inv.datacenter_name(c)).filter(|x| !x.is_empty()).collect();
        let mmn = info.and_then(|i| i.get("master_management_network"));
        let rng = mmn.and_then(|m| m.get("address_range"));
        let ncp = info.and_then(|i| i.get("ncp_cluster_network_info"));
        let vpcn = info.and_then(|i| i.get("vpc_network"));
        let wl = info.and_then(|i| i.get("workload_networks"));
        let primary = wl.and_then(|x| x.get("supervisor_primary_workload_network"));
        let mut wl_names: Vec<String> = arr(wl.and_then(|x| x.get("network_list"))).iter().map(|x| s(x, "network")).collect();
        if wl_names.is_empty() {
            for c in cls {
                wl_names.extend(w.cluster_nets.get(c).map(|v| v.iter().map(|x| s(x, "network")).collect::<Vec<_>>()).unwrap_or_default());
            }
        }
        let lbs = join(arr(info.and_then(|i| i.get("load_balancers"))).iter().map(|lb| {
            let mut t = s(lb, "id");
            let p = s(lb, "provider");
            if !p.is_empty() {
                t.push_str(&format!(" ({p})"));
            }
            let vip = ranges(lb.get("address_ranges"));
            if !vip.is_empty() {
                t.push_str(&format!(" VIPs {vip}"));
            }
            let servers: Vec<String> = arr(lb.pointer("/ha_proxy_info/servers"))
                .iter()
                .chain(lb.pointer("/avi_info/server"))
                .map(|x| {
                    let h = s(x, "host");
                    let p = s(x, "port");
                    if p.is_empty() { h } else { format!("{h}:{p}") }
                })
                .filter(|x| !x.is_empty())
                .collect();
            if !servers.is_empty() {
                t.push_str(&format!(" servers {}", servers.join(" ")));
            }
            t
        }));
        let nsx_proj_id = sp(vpcn, "nsx_project");
        let libs = {
            let mut l: Vec<String> = Vec::new();
            let d = sp(info, "default_kubernetes_service_content_library");
            if !d.is_empty() {
                l.push(n.library(&d));
            }
            for x in arr(info.and_then(|i| i.get("content_libraries"))) {
                let name = n.library(&s(x, "content_library"));
                if !l.contains(&name) {
                    l.push(name);
                }
            }
            join(l)
        };
        let installed = join(w.installed.get(id).or_else(|| cls.iter().find_map(|c| w.installed.get(c))).map(|v| v.as_slice()).unwrap_or(&[]).iter().map(|x| {
            let v = [s(x, "current_version"), s(x, "version"), s(x, "desired_version")].into_iter().find(|v| !v.is_empty()).unwrap_or_default();
            let nm = svc_name(&s(x, "supervisor_service"));
            if v.is_empty() { nm } else { format!("{nm} {v}") }
        }));
        let stats = summary.and_then(|x| x.get("stats")).or_else(|| info.and_then(|i| i.get("stat_summary")));
        let mut msgs: Vec<String> = Vec::new();
        for v in [summary, info].into_iter().flatten() {
            for m in messages(v).split("; ").filter(|m| !m.is_empty()) {
                if !msgs.iter().any(|x| x == m) {
                    msgs.push(m.to_string());
                }
            }
        }
        let api_ep = sp(summary, "apiendpoint");
        let mut r = vec![
            Cell::from(name.clone()),
            Cell::from(id.clone()),
            Cell::from(config),
            Cell::from(k8s),
            Cell::from(sp(sw, "current_version")),
            Cell::from(join(strs(sw.and_then(|x| x.get("available_versions"))))),
            Cell::from(sp(sw, "last_upgraded_date")),
            Cell::from(join(cls.iter().map(|c| n.cluster(c)))),
            Cell::from(join(dcs)),
            Cell::from(join(zones)),
            Cell::from(sp(info, "size_hint")),
            Cell::from(sp(info, "network_provider")),
            Cell::from(n.addr(&api_ep)),
            Cell::from(n.addr(&sp(info, "api_server_management_endpoint"))),
            Cell::from(n.addr(&sp(info, "api_server_cluster_endpoint"))),
            Cell::from(join(strs(info.and_then(|i| i.get("master_dns_names"))).iter().map(|x| n.addr(x)))),
            Cell::from(join(strs(info.and_then(|i| i.get("api_servers"))).iter().map(|x| n.addr(x)))),
            Cell::from(n.network(&sp(mmn, "network"))),
            Cell::from(sp(mmn, "mode")),
            Cell::from(n.ip(&sp(rng, "starting_address"))),
            Cell::int(num(rng, "address_count")),
            Cell::from(sp(rng, "subnet_mask")),
            Cell::from(n.ip(&sp(rng, "gateway"))),
            Cell::from(n.ip(&sp(mmn, "floating_ip"))),
            Cell::from(join(strs(info.and_then(|i| i.get("master_dns"))))),
            Cell::from(join(strs(info.and_then(|i| i.get("master_dns_search_domains"))))),
            Cell::from(join(strs(info.and_then(|i| i.get("master_ntp_servers"))))),
            Cell::from(join(strs(info.and_then(|i| i.get("worker_dns"))))),
            Cell::from(join(strs(info.and_then(|i| i.get("workload_ntp_servers"))))),
            Cell::from(sp(primary, "network")),
            Cell::from(join(wl_names)),
            Cell::from(info.and_then(|i| i.get("service_cidr")).map(cidr).unwrap_or_default()),
            Cell::from(cidrs(ncp.and_then(|x| x.get("pod_cidrs")))),
            Cell::from(cidrs(ncp.and_then(|x| x.get("ingress_cidrs")))),
            Cell::from(cidrs(ncp.and_then(|x| x.get("egress_cidrs")))),
            Cell::int(num(ncp, "namespace_subnet_prefix")),
            Cell::bool(boolean(ncp, "routed_mode")),
            Cell::from(n.dvs(&sp(ncp, "cluster_distributed_switch"))),
            Cell::from(sp(ncp, "nsx_edge_cluster")),
            Cell::from(sp(ncp, "nsx_tier0_gateway")),
            Cell::from(n.nsx_project(&nsx_proj_id)),
            Cell::from(n.profile(&nsx_proj_id, &sp(vpcn, "vpc_connectivity_profile"))),
            Cell::from(cidrs(vpcn.and_then(|x| x.get("default_private_cidrs")))),
            Cell::from(lbs),
            Cell::from(n.policy(&sp(info, "master_storage_policy"))),
            Cell::from(n.policy(&sp(info, "ephemeral_storage_policy"))),
            Cell::from(n.policy(&sp(info.and_then(|i| i.get("image_storage")), "storage_policy"))),
            Cell::from(sp(info, "default_image_registry").or_host(info.and_then(|i| i.get("default_image_registry")))),
            Cell::from(libs),
            Cell::bool(boolean(info, "vsphere_pods_enabled")),
            Cell::bool(boolean(info, "supervisor_services_enabled")),
            Cell::int(num(stats, "cpu_used")),
            Cell::int(num(stats, "cpu_capacity")),
            Cell::int(num(stats, "memory_used")),
            Cell::int(num(stats, "memory_capacity")),
            Cell::int(num(stats, "storage_used")),
            Cell::int(num(stats, "storage_capacity")),
            Cell::I(ns_by_sup.get(id).map(|v| v.len()).unwrap_or(0) as i64),
            Cell::from(installed),
            Cell::from(msgs.join("; ")),
        ];
        r.extend(sdk());
        out.supervisor.push((sort_key(&name), r));

        // ---- vSupervisorNet
        let mut nets: Vec<(Value, bool)> = Vec::new();
        if let Some(p) = primary {
            nets.push((p.clone(), true));
        }
        for x in arr(wl.and_then(|x| x.get("network_list"))) {
            if !nets.iter().any(|(y, _)| s(y, "network") == s(x, "network")) {
                nets.push((x.clone(), false));
            }
        }
        for c in cls {
            for x in w.cluster_nets.get(c).map(|v| v.as_slice()).unwrap_or(&[]) {
                if !nets.iter().any(|(y, _)| s(y, "network") == s(x, "network")) {
                    nets.push((x.clone(), false));
                }
            }
        }
        for (i, (net, is_primary)) in nets.iter().enumerate() {
            let vs = net.get("vsphere_network");
            let nx = net.get("nsx_network");
            let mut r = vec![
                Cell::from(name.clone()),
                Cell::from(s(net, "network")),
                Cell::B(*is_primary),
                Cell::from(s(net, "network_provider")),
                Cell::from(n.network(&sp(vs, "portgroup"))),
                Cell::from(sp(vs, "ip_assignment_mode")),
                Cell::from(ranges(vs.and_then(|x| x.get("address_ranges")))),
                Cell::from(sp(vs, "subnet_mask")),
                Cell::from(sp(vs, "gateway")),
                Cell::from(cidrs(nx.and_then(|x| x.get("namespace_network_cidrs")))),
                Cell::from(cidrs(nx.and_then(|x| x.get("ingress_cidrs")))),
                Cell::from(cidrs(nx.and_then(|x| x.get("egress_cidrs")))),
                Cell::from(sp(nx, "nsx_tier0_gateway")),
                Cell::int(num(nx, "subnet_prefix_length")),
                Cell::bool(boolean(nx, "routed_mode")),
                Cell::from(join(strs(net.get("namespaces")))),
            ];
            r.extend(sdk());
            out.network.push((format!("{}\u{0}{i:04}", sort_key(&name)), r));
        }
    }

    // ---- vSupervisorService
    let mut svc_ids: Vec<String> = w.services.iter().map(|x| s(x, "supervisor_service")).collect();
    for v in w.installed.values() {
        for x in v {
            let id = s(x, "supervisor_service");
            if !svc_ids.contains(&id) {
                svc_ids.push(id);
            }
        }
    }
    for id in svc_ids.iter().filter(|x| !x.is_empty()) {
        let sum = w.services.iter().find(|x| s(x, "supervisor_service") == *id);
        let info = w.service_info.get(id);
        let name = svc_name(id);
        let state = [sp(sum, "state"), sp(info, "state")].into_iter().find(|x| !x.is_empty()).unwrap_or_default();
        let versions = join(w.service_versions.get(id).map(|v| v.as_slice()).unwrap_or(&[]).iter().map(|v| s(v, "version")));
        let desc = text(info.and_then(|i| i.get("description")));
        let desc = if desc.is_empty() { sp(info, "description") } else { desc };
        let mut wrote = false;
        for (sid, list) in &w.installed {
            for x in list.iter().filter(|x| s(x, "supervisor_service") == *id) {
                let sup = sup_of_cluster.get(sid).cloned().unwrap_or_else(|| sid.clone());
                let mut r = vec![
                    Cell::from(name.clone()),
                    Cell::from(id.clone()),
                    Cell::from(state.clone()),
                    Cell::from(desc.clone()),
                    Cell::from(versions.clone()),
                    Cell::from(sname(&sup)),
                    Cell::from([s(x, "current_version"), s(x, "version")].into_iter().find(|v| !v.is_empty()).unwrap_or_default()),
                    Cell::from(s(x, "desired_version")),
                    Cell::from(s(x, "config_status")),
                ];
                r.extend(sdk());
                out.service.push((format!("{}\u{0}{}", sort_key(&name), sort_key(&sname(&sup))), r));
                wrote = true;
            }
        }
        if !wrote {
            let mut r = vec![
                Cell::from(name.clone()),
                Cell::from(id.clone()),
                Cell::from(state),
                Cell::from(desc),
                Cell::from(versions),
                Cell::E,
                Cell::E,
                Cell::E,
                Cell::E,
            ];
            r.extend(sdk());
            out.service.push((sort_key(&name), r));
        }
    }

    // ---- vNamespace
    for ns in &w.namespaces {
        let id = s(ns, "namespace");
        let info = w.ns_info.get(&id);
        let sup = ns_sup(ns);
        let cls: Vec<String> = sups.iter().find(|x| x.0 == sup).map(|x| x.1.clone()).unwrap_or_else(|| {
            let c = s(ns, "cluster");
            if c.is_empty() { Vec::new() } else { vec![c] }
        });
        let config = [s(ns, "config_status"), sp(info, "config_status")].into_iter().find(|x| !x.is_empty()).unwrap_or_default();
        if config == "ERROR" {
            health.add(&id, "vSphere Namespace configuration status is ERROR.".into(), "Supervisor");
        }
        let stats = ns.get("stats").or_else(|| info.and_then(|i| i.get("stats")));
        let rs = info.and_then(|i| i.get("resource_spec"));
        let policies = join(arr(info.and_then(|i| i.get("storage_specs"))).iter().map(|x| {
            let p = n.policy(&s(x, "policy"));
            match num(Some(x), "limit") {
                Some(l) => format!("{p} ({l} MiB)"),
                None => p,
            }
        }));
        let vms = info.and_then(|i| i.get("vm_service_spec"));
        let mut libs: Vec<String> = strs(vms.and_then(|x| x.get("content_libraries"))).iter().map(|l| n.library(l)).collect();
        for l in arr(info.and_then(|i| i.get("content_libraries"))) {
            let name = n.library(&s(l, "content_library"));
            if !libs.contains(&name) {
                libs.push(name);
            }
        }
        let net = info.and_then(|i| i.get("network_spec"));
        let vpc = net.and_then(|x| x.get("vpc_network"));
        let provider = [sp(net, "network_provider"), sp(info, "network_provider")].into_iter().find(|x| !x.is_empty()).unwrap_or_default();
        let vpc_id = sp(vpc, "vpc");
        let access = join(arr(info.and_then(|i| i.get("access_list"))).iter().map(|a| {
            let mut sub = s(a, "subject");
            let d = s(a, "domain");
            if !d.is_empty() {
                sub = format!("{sub}@{d}");
            }
            format!("{sub} ({})", s(a, "role"))
        }));
        let creator = info.and_then(|i| i.get("creator")).map(|c| {
            let d = s(c, "domain");
            if d.is_empty() { s(c, "subject") } else { format!("{}@{d}", s(c, "subject")) }
        });
        let self_service = boolean(Some(ns), "self_service_namespace").or(boolean(info, "self_service_namespace"));
        let mut r = vec![
            Cell::from(id.clone()),
            Cell::from(sname(&sup)),
            Cell::from(join(cls.iter().map(|c| n.cluster(c)))),
            Cell::from(config),
            Cell::from([s(ns, "description"), sp(info, "description")].into_iter().find(|x| !x.is_empty()).unwrap_or_default()),
            Cell::bool(self_service),
            Cell::from(creator.unwrap_or_default()),
            Cell::int(num(stats, "cpu_used")),
            Cell::int(num(stats, "memory_used")),
            Cell::int(num(stats, "storage_used")),
            Cell::int(num(rs, "cpu_limit")),
            Cell::int(num(rs, "memory_limit")),
            Cell::int(num(rs, "storage_request_limit")),
            Cell::from(policies),
            Cell::from(join(strs(vms.and_then(|x| x.get("vm_classes"))))),
            Cell::from(join(libs)),
            Cell::from(join(arr(info.and_then(|i| i.get("zones"))).iter().map(|z| s(z, "zone")))),
            Cell::from(provider),
            Cell::from(join(strs(info.and_then(|i| i.get("networks"))))),
            Cell::from(vpc_name(w, &vpc_id)),
            Cell::from(cidrs(vpc.and_then(|x| x.pointer("/vpc_config/private_cidrs")))),
            Cell::int(num(vpc, "default_subnet_size")),
            Cell::from(access),
            Cell::from(info.map(messages).unwrap_or_default()),
        ];
        r.extend(sdk());
        out.namespace.push((sort_key(&id), r));
    }

    // ---- vVMClass
    for c in &w.vm_classes {
        let id = s(c, "id");
        let dev = c.get("devices");
        let vgpu = join(arr(dev.and_then(|d| d.get("vgpu_devices"))).iter().map(|x| s(x, "profile_name")));
        let dpio = join(arr(dev.and_then(|d| d.get("direct_path_io_devices"))).iter().map(|x| {
            let custom = s(x, "custom_label");
            if !custom.is_empty() {
                return custom;
            }
            format!("{}:{}", s(x, "vendor_id"), s(x, "device_id"))
        }));
        let mut r = vec![
            Cell::from(id.clone()),
            Cell::int(num(Some(c), "cpu_count")),
            Cell::int(num(Some(c), "memory_mb").or(num(Some(c), "memory_MB"))),
            Cell::int(num(Some(c), "cpu_reservation")),
            Cell::int(num(Some(c), "memory_reservation")),
            Cell::from(vgpu),
            Cell::from(dpio),
            Cell::from(join(strs(c.get("namespaces")))),
            Cell::I(arr(c.get("vms")).len() as i64),
            Cell::from(s(c, "config_status")),
            Cell::from(s(c, "description")),
        ];
        r.extend(sdk());
        out.vm_class.push((sort_key(&id), r));
    }

    // ---- vZone
    for z in &w.zones {
        let id = s(z, "zone");
        let cls = w.zone_clusters.get(&id).cloned().unwrap_or_default();
        let mut sv: Vec<String> = Vec::new();
        for (sid, topo) in &w.topology {
            if topo.iter().any(|t| s(t, "zone") == id) {
                sv.push(sname(sid));
            }
        }
        let nss = join(w.ns_info.iter().filter(|(_, i)| arr(i.get("zones")).iter().any(|x| s(x, "zone") == id)).map(|(k, _)| k.clone()).collect::<BTreeSet<_>>());
        let mut r = vec![
            Cell::from(id.clone()),
            Cell::from(sp(z.get("info"), "description")),
            Cell::from(join(cls.iter().map(|c| n.cluster(c)))),
            Cell::from(join(sv)),
            Cell::from(nss),
        ];
        r.extend(sdk());
        out.zone.push((sort_key(&id), r));
    }

    // ---- NSX projects (namespace-management view merged with the vCenter network view)
    let mut projects: Vec<(String, String, String, Option<&Value>)> = Vec::new(); // id, name, external id, rich
    for p in &w.nsx_projects {
        projects.push((s(p, "project"), s(p, "name"), String::new(), Some(p)));
    }
    for p in &w.net_projects {
        let (i, nm, e) = ident(p, "project");
        if let Some(x) = projects.iter_mut().find(|x| x.0 == i || (!nm.is_empty() && x.1 == nm) || (!e.is_empty() && x.3.map(|r| s(r, "nsx_path")) == Some(e.clone()))) {
            x.2 = e;
            continue;
        }
        projects.push((i, nm, e, None));
    }
    let proj_key_of_net = |net_id: &str| -> String {
        // The namespace-management project id matching a vCenter network project id.
        let (_, nm, e) = w.net_projects.iter().map(|p| ident(p, "project")).find(|x| x.0 == net_id).unwrap_or_default();
        projects.iter().find(|x| x.0 == net_id || (!nm.is_empty() && x.1 == nm) || (!e.is_empty() && x.2 == e)).map(|x| x.0.clone()).unwrap_or_else(|| net_id.to_string())
    };
    // VPCs per project: rich (namespace-management) merged with the network view.
    struct Vpc {
        id: String,
        name: String,
        path: String,
        ext: String,
        profile: String,
        private: Vec<String>,
        net_key: Option<(String, String)>,
    }
    let mut vpcs: BTreeMap<String, Vec<Vpc>> = BTreeMap::new();
    for (pid, list) in &w.nsx_vpcs {
        for v in list {
            vpcs.entry(pid.clone()).or_default().push(Vpc {
                id: s(v, "vpc"),
                name: s(v, "name"),
                path: s(v, "nsx_path"),
                ext: String::new(),
                profile: s(v, "vpc_connectivity_profile"),
                private: strs(v.get("private_ips")),
                net_key: None,
            });
        }
    }
    for (net_pid, list) in &w.net_vpcs {
        let pid = proj_key_of_net(net_pid);
        let entry = vpcs.entry(pid).or_default();
        for v in list {
            let (i, nm, e) = ident(v, "vpc");
            let key = Some((net_pid.clone(), i.clone()));
            if let Some(x) = entry.iter_mut().find(|x| x.id == i || (!nm.is_empty() && x.name == nm) || (!e.is_empty() && x.path == e)) {
                x.ext = e;
                x.net_key = key;
                continue;
            }
            entry.push(Vpc { id: i, name: nm, path: String::new(), ext: e, profile: String::new(), private: Vec::new(), net_key: key });
        }
    }

    for (pid, name, ext, rich) in &projects {
        let mut r = vec![
            Cell::from(name.clone()),
            Cell::from(pid.clone()),
            Cell::bool(boolean(*rich, "default_project")),
            Cell::from(sp(*rich, "description")),
            Cell::from(sp(*rich, "nsx_path")),
            Cell::from(ext.clone()),
            Cell::from(join(arr(rich.and_then(|x| x.get("gateways"))).iter().map(|g| {
                let n = s(g, "nsx_gateway_name");
                if n.is_empty() { s(g, "nsx_gateway_path") } else { n }
            }))),
            Cell::from(join(arr(rich.and_then(|x| x.get("edge_clusters"))).iter().map(|g| {
                let n = s(g, "edge_cluster_name");
                if n.is_empty() { s(g, "edge_cluster_path") } else { n }
            }))),
            Cell::from(join(arr(rich.and_then(|x| x.get("external_ipv4_blocks"))).iter().map(block_label))),
            Cell::from(join(arr(rich.and_then(|x| x.get("vpc_connectivity_profiles"))).iter().map(|x| s(x, "name")))),
            Cell::I(vpcs.get(pid).map(|v| v.len()).unwrap_or(0) as i64),
        ];
        r.extend(sdk());
        out.project.push((sort_key(name), r));
    }
    let pname = |pid: &str| projects.iter().find(|x| x.0 == pid).map(|x| x.1.clone()).unwrap_or_else(|| pid.to_string());

    // ---- vVPC and vVPCSubnet
    for (pid, list) in &vpcs {
        for v in list {
            let subnets = v.net_key.as_ref().and_then(|k| w.net_subnets.get(k)).map(|x| x.as_slice()).unwrap_or(&[]);
            let nss: BTreeSet<String> = w
                .ns_info
                .iter()
                .filter(|(_, i)| {
                    let x = i.pointer("/network_spec/vpc_network/vpc").and_then(|x| x.as_str()).unwrap_or("");
                    !x.is_empty() && (x == v.id || x == v.name || x == v.path)
                })
                .map(|(k, _)| k.clone())
                .collect();
            let mut r = vec![
                Cell::from(v.name.clone()),
                Cell::from(v.id.clone()),
                Cell::from(pname(pid)),
                Cell::from(v.path.clone()),
                Cell::from(v.ext.clone()),
                Cell::from(n.profile(pid, &v.profile)),
                Cell::from(join(v.private.iter().cloned())),
                Cell::I(subnets.len() as i64),
                Cell::from(join(nss)),
            ];
            r.extend(sdk());
            let vk = format!("{}\u{0}{}", sort_key(&pname(pid)), sort_key(&v.name));
            out.vpc.push((vk.clone(), r));
            for (i, sn) in subnets.iter().enumerate() {
                let (sid, sname_, sext) = ident(sn, "subnet");
                let mut r = vec![
                    Cell::from(sname_.clone()),
                    Cell::from(sid),
                    Cell::from(sext),
                    Cell::from(v.name.clone()),
                    Cell::from(v.id.clone()),
                    Cell::from(pname(pid)),
                ];
                r.extend(sdk());
                out.subnet.push((format!("{vk}\u{0}{}\u{0}{i:05}", sort_key(&sname_)), r));
            }
        }
    }

    // ---- vVPCProfile and vIPBlock
    let mut blocks: BTreeMap<(String, String, String), (Value, BTreeSet<String>)> = BTreeMap::new();
    for (pid, rich) in projects.iter().map(|x| (x.0.clone(), x.3)) {
        for b in arr(rich.and_then(|x| x.get("external_ipv4_blocks"))) {
            blocks.entry((pid.clone(), "External".into(), block_key(b))).or_insert_with(|| (b.clone(), BTreeSet::new()));
        }
    }
    for (pid, list) in &w.nsx_profiles {
        for p in list {
            let pname_ = s(p, "name");
            let tgw = p.get("transit_gateway");
            let mut r = vec![
                Cell::from(pname_.clone()),
                Cell::from(s(p, "profile")),
                Cell::from(pname(pid)),
                Cell::bool(boolean(Some(p), "default_profile")),
                Cell::from(s(p, "description")),
                Cell::from(s(p, "nsx_path")),
                Cell::from(sp(tgw, "nsx_path")),
                Cell::from(sp(tgw, "network_stack")),
                Cell::from(join(arr(p.get("external_ip_blocks")).iter().map(block_label))),
                Cell::from(join(arr(p.get("privatetgw_ip_blocks")).iter().map(block_label))),
            ];
            r.extend(sdk());
            out.profile.push((format!("{}\u{0}{}", sort_key(&pname(pid)), sort_key(&pname_)), r));
            for (kind, key) in [("External", "external_ip_blocks"), ("Private TGW", "privatetgw_ip_blocks")] {
                for b in arr(p.get(key)) {
                    let e = blocks.entry((pid.clone(), kind.into(), block_key(b))).or_insert_with(|| (b.clone(), BTreeSet::new()));
                    if e.0.get("used_ip_count").is_none() && b.get("used_ip_count").is_some() {
                        e.0 = b.clone();
                    }
                    e.1.insert(pname_.clone());
                }
            }
        }
    }
    for ((pid, kind, _), (b, profiles)) in &blocks {
        let mut cl: Vec<String> = Vec::new();
        if let Some(c) = b.get("cidr") {
            cl.push(cidr(c));
        }
        for c in arr(b.get("cidrs")) {
            let c = cidr(c);
            if !cl.contains(&c) {
                cl.push(c);
            }
        }
        let mut avail: Vec<String> = arr(b.get("available_ip_ranges")).iter().map(range).collect();
        for u in arr(b.get("cidr_usages")).iter().chain(arr(b.get("range_usages"))) {
            for a in arr(u.get("available_ip_ranges")) {
                let a = range(a);
                if !avail.contains(&a) {
                    avail.push(a);
                }
            }
        }
        let label = s(b, "name");
        let label = if label.is_empty() { s(b, "path") } else { label };
        let mut r = vec![
            Cell::from(label.clone()),
            Cell::from(pname(pid)),
            Cell::from(kind.clone()),
            Cell::from(s(b, "path")),
            Cell::from(join(cl)),
            Cell::from(ranges(b.get("ranges"))),
            Cell::int(num(Some(b), "used_ip_count")),
            Cell::int(num(Some(b), "available_ip_count")),
            Cell::from(join(avail)),
            Cell::from(join(profiles.iter().cloned())),
        ];
        r.extend(sdk());
        out.ip_block.push((format!("{}\u{0}{kind}\u{0}{}", sort_key(&pname(pid)), sort_key(&label)), r));
    }
    out
}

fn block_key(b: &Value) -> String {
    let p = s(b, "path");
    if p.is_empty() { s(b, "name") } else { p }
}

/// "name (cidr, cidr)" for an IP block.
fn block_label(b: &Value) -> String {
    let name = s(b, "name");
    let name = if name.is_empty() { s(b, "path") } else { name };
    let mut cl: Vec<String> = b.get("cidr").map(cidr).into_iter().filter(|x| !x.is_empty()).collect();
    for c in arr(b.get("cidrs")) {
        let c = cidr(c);
        if !cl.contains(&c) {
            cl.push(c);
        }
    }
    if cl.is_empty() {
        name
    } else {
        format!("{name} ({})", cl.join(" "))
    }
}

fn vpc_name(w: &Wcp, id: &str) -> String {
    if id.is_empty() {
        return String::new();
    }
    for v in w.nsx_vpcs.values().flatten() {
        if s(v, "vpc") == id || s(v, "nsx_path") == id {
            return s(v, "name");
        }
    }
    for v in w.net_vpcs.values().flatten() {
        let (i, n, e) = ident(v, "vpc");
        if (i == id || e == id) && !n.is_empty() {
            return n;
        }
    }
    id.to_string()
}

trait OrHost {
    fn or_host(self, v: Option<&Value>) -> String;
}

impl OrHost for String {
    /// `default_image_registry` is an object ({hostname, port}) on some releases.
    fn or_host(self, v: Option<&Value>) -> String {
        if !self.is_empty() {
            return self;
        }
        match v {
            Some(o @ Value::Object(_)) => {
                let h = s(o, "hostname");
                let p = s(o, "port");
                if h.is_empty() || p.is_empty() { h } else { format!("{h}:{p}") }
            }
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{headers, Dynamic, Sheet};
    use serde_json::json;

    #[test]
    fn rows_match_headers() {
        let mut w = Wcp { clusters: vec![json!({"cluster": "domain-c8", "cluster_name": "C1", "config_status": "ERROR", "kubernetes_status": "READY"})], ..Default::default() };
        w.cluster_info.insert(
            "domain-c8".into(),
            json!({"api_server_management_endpoint": "192.168.1.5", "api_servers": ["192.168.1.6"],
                   "master_management_network": {"address_range": {"starting_address": "192.168.1.6", "address_count": 5, "gateway": "192.168.1.1"}},
                   "workload_networks": {"supervisor_primary_workload_network": {"network": "wl", "vsphere_network": {"gateway": "10.0.0.1"}}}}),
        );
        w.namespaces = vec![json!({"namespace": "ns1", "cluster": "domain-c8", "config_status": "RUNNING"})];
        w.services = vec![json!({"supervisor_service": "svc", "display_name": "Svc", "state": "ACTIVATED"})];
        w.installed.insert("domain-c8".into(), vec![json!({"supervisor_service": "svc", "version": "1.0"})]);
        w.vm_classes = vec![json!({"id": "small", "cpu_count": 2, "memory_mb": 2048})];
        w.zones = vec![json!({"zone": "z1", "info": {"description": "d"}})];
        w.nsx_projects = vec![json!({"project": "p", "name": "P", "external_ipv4_blocks": [{"path": "/b", "name": "b", "cidr": {"address": "10.9.0.0", "prefix": 24}}]})];
        w.nsx_vpcs.insert("p".into(), vec![json!({"vpc": "v", "name": "V", "private_ips": ["172.16.0.0/24"]})]);
        w.nsx_profiles.insert("p".into(), vec![json!({"profile": "pr", "name": "PR", "privatetgw_ip_blocks": [{"path": "/t", "name": "t"}]})]);
        w.net_projects = vec![json!({"project": {"id": "p", "name": "P", "external_id": "/orgs/default/projects/p"}})];
        w.net_vpcs.insert("p".into(), vec![json!({"vpc": {"id": "v", "name": "V", "external_id": "/x"}})]);
        w.net_subnets.insert(("p".into(), "v".into()), vec![json!({"subnet": {"id": "s", "name": "S", "external_id": "/x/s"}})]);
        let inv = Inv::default();
        let anon = Anon::new(b"k", false);
        let mut h = Health::default();
        let r = rows(&w, &inv, Some(&anon), &mut h);
        let d = Dynamic::default();
        for (sheet, rows) in [
            (Sheet::VSupervisor, &r.supervisor),
            (Sheet::VSupervisorNet, &r.network),
            (Sheet::VSupervisorService, &r.service),
            (Sheet::VNamespace, &r.namespace),
            (Sheet::VVmClass, &r.vm_class),
            (Sheet::VZone, &r.zone),
            (Sheet::VNsxProject, &r.project),
            (Sheet::VVpc, &r.vpc),
            (Sheet::VVpcSubnet, &r.subnet),
            (Sheet::VVpcProfile, &r.profile),
            (Sheet::VIpBlock, &r.ip_block),
        ] {
            assert!(!rows.is_empty(), "{}", sheet.name());
            for (_, row) in rows {
                assert_eq!(row.len(), headers(sheet, &d).len(), "{}", sheet.name());
            }
        }
        // Supervisor addresses are anonymized; the workload network gateway and CIDRs are not.
        let sup = &r.supervisor[0].1;
        let hd = headers(Sheet::VSupervisor, &d);
        let col = |n: &str| sup[hd.iter().position(|x| x == n).unwrap()].clone();
        assert_eq!(col("API server management endpoint"), Cell::from(anon.ip("192.168.1.5")));
        assert_eq!(col("Control plane starting IP"), Cell::from(anon.ip("192.168.1.6")));
        assert_eq!(col("Supervisor Services"), Cell::from("Svc 1.0".to_string()));
        let net = &r.network[0].1;
        let nh = headers(Sheet::VSupervisorNet, &d);
        assert_eq!(net[nh.iter().position(|x| x == "Gateway").unwrap()], Cell::from("10.0.0.1".to_string()));
        assert_eq!(h.rows.len(), 1);
        assert_eq!(r.ip_block.len(), 2);
    }

    #[test]
    fn ranges_and_cidrs() {
        assert_eq!(range(&json!({"address": "10.0.0.10", "count": 5})), "10.0.0.10-10.0.0.14");
        assert_eq!(range(&json!({"address": "10.0.0.10", "count": 1})), "10.0.0.10");
        assert_eq!(range(&json!({"address": "fd00::1", "count": 2})), "fd00::1-fd00::2");
        assert_eq!(cidrs(Some(&json!([{"address": "10.244.0.0", "prefix": 20}, {"address": "10.96.0.0", "prefix": 12}]))), "10.244.0.0/20, 10.96.0.0/12");
        assert_eq!(list(Some(&json!({"projects": [1, 2]})), "projects").len(), 2);
        assert_eq!(list(Some(&json!([1])), "x").len(), 1);
        assert_eq!(list(Some(&json!({"other": [1, 2, 3]})), "x").len(), 3);
        assert_eq!(strs(Some(&json!(["domain-c8", "domain-c9"]))), vec!["domain-c8", "domain-c9"]);
    }
}
