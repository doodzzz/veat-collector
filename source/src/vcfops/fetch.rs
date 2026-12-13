//! Everything the VCF Operations workbook needs, read once (see `mod.rs` for the APIs).

use super::{Ops, Service};
use crate::collect::Opts;
use crate::events;
use crate::jsheet::{cert_info, text};
use crate::vcd::Got;
use futures::stream::{self, StreamExt};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::Ordering;

/// Per-object reads at once.
const PAR: usize = 8;
/// Adapter kinds whose resources describe the VCF fleet in VCF Operations: the VCF integration,
/// Infrastructure Health (VCF deployments, domains, SDDC Manager, vCenter, NSX, vSAN and the VCF
/// Operations components), Infrastructure Management (Identity Broker), the VCF Management
/// Services adapter (what runs on the VCF Services Runtime), Real-time Metrics and Configuration
/// Management.
pub const INVENTORY_KINDS: &[&str] = &["VcfAdapter", "VMWARE_INFRA_HEALTH", "VMWARE_INFRA_MANAGEMENT", "VMSP", "VCF_OBS_DATA_PLATFORM", "VCF_UNIFIED_CONFIG"];
/// Resources asked per properties request.
const PROPS_BATCH: usize = 50;
/// Properties kept for ESX hosts (a host has about 170).
const HOST_PROPS: &[&str] = &[
    "summary|parentVcenter", "summary|parentCluster", "summary|parentDatacenter", "summary|version", "summary|version_4d", "runtime|connectionState", "runtime|maintenanceState",
    "runtime|powerState",
];
/// Appliance nodes and their clusters other adapters report: VCF Operations itself (analytics
/// nodes, cloud proxies), NSX Manager and Avi Load Balancer controllers.
pub const NODE_KINDS: &[(&str, &[&str])] = &[
    ("vCenter Operations Adapter", &["vC-Ops-Cluster", "vC-Ops-Node", "Cloud-Proxy"]),
    ("NSXTAdapter", &["ManagementCluster", "ManagementNode"]),
    ("AviAdapter", &["ControllerCluster", "AviControllerNode"]),
];
/// Properties kept for those nodes and clusters (a VCF Operations node has hundreds).
const NODE_PROPS: &[&str] = &[
    "build_number", "config|numOfvCpus", "ClusterState", "FQDN", "ManagementIP", "NSXTManagerNodeVersion", "FormFactor", "ConnectivityStatus|ManagerConnectivityProperty",
    "HasVipAssigned", "VIPv4", "OverallClusterStatus", "NSXTProductVersion", "Configuration|NodeIP", "Configuration|NodeName", "Configuration|NodeRole", "Configuration|AviNodeVersion",
    "Status|NodeStatus", "Configuration|ClusterName", "Configuration|AviVersion", "Configuration|ClusterFQDN", "Status|ClusterState",
];
/// Management Services adapter: resource kinds of the services themselves (their parent is the
/// VCF Services Runtime cluster); everything else is a part of one of them.
pub const VMSP_APPS: &[&str] = &["vcf-fleet-lcm", "vcf-fleet-depot", "salt-raas", "ops-logs", "vcf-sddc-lcm", "salt", "vidb", "telemetry-acceptor", "vcf-obs-data-platform", "vsp"];

/// A property that is or holds a secret (by the last part of its name: "config|adminPassword").
fn secret_prop(name: &str) -> bool {
    secret_key(name.rsplit('|').next().unwrap_or(name))
}

/// Properties of resources, 50 per request: resource id -> [{name, value}], secrets left out.
async fn properties(ops: &Ops, what: &str, ids: &[String], keep: Option<&[&str]>) -> HashMap<String, Vec<Value>> {
    let batches: Vec<Vec<String>> = ids.chunks(PROPS_BATCH).map(|c| c.to_vec()).collect();
    let got: Vec<Option<Value>> = stream::iter(batches)
        .map(|b| async move {
            let q = b.iter().map(|i| format!("resourceId={}", crate::vcd::qenc(i))).collect::<Vec<_>>().join("&");
            ops.value(what, &format!("/api/resources/properties?{q}"), None).await
        })
        .buffered(PAR)
        .collect()
        .await;
    let mut props = HashMap::new();
    for v in got.into_iter().flatten() {
        for rp in v.get("resourcePropertiesList").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
            let list: Vec<Value> = rp
                .get("property")
                .and_then(|x| x.as_array())
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|p| {
                    let n = text(p.get("name"));
                    !secret_prop(&n) && keep.is_none_or(|k| k.iter().any(|x| x.eq_ignore_ascii_case(&n)))
                })
                .collect();
            props.insert(text(rp.get("resourceId")), list);
        }
    }
    props
}

#[derive(Default)]
pub struct Data {
    /// Token acquire answer without the token (roles) plus `version`.
    pub session: Value,
    pub node_status: Value,
    pub node_services: Vec<Value>,
    /// Management services registered in VCF Operations (`_certSubject`, `_certExpiry` added,
    /// certificate chains dropped).
    pub services: Vec<Value>,
    /// Adapter kind of the VMware Cloud Foundation integration.
    pub vcf_kind: String,
    /// Adapter kind key -> name.
    pub kinds: HashMap<String, String>,
    /// VCF integration accounts (adapter instances VCF Operations accepts as VCF integrations),
    /// password identifiers left out; `_integration` = its `/api/integrations/vcf/{id}` answer.
    pub adapters: Vec<Value>,
    /// Every adapter instance (what VCF Operations monitors), password identifiers left out.
    pub monitored: Vec<Value>,
    /// `{integration, integrationName, domainId, vcUrl, state}`.
    pub domains: Vec<Value>,
    /// Resources of the VCF related adapter kinds (`INVENTORY_KINDS`), `_props` = [{name, value}].
    pub inventory: Vec<Value>,
    /// Fleet Lifecycle reads that failed: (what, error).
    pub fleet_errors: Vec<(String, String)>,
    /// ESX hosts VCF Operations' vCenter adapters report, `_props` limited to `HOST_PROPS`.
    pub hosts: Vec<Value>,
    /// Appliance nodes and clusters of `NODE_KINDS`, `_props` limited to `NODE_PROPS`.
    pub nodes: Vec<Value>,
    /// Management Services: application resource id -> its children (services, databases).
    pub vmsp_children: HashMap<String, Vec<Value>>,
    /// Fleet Lifecycle: `{address, version, system, health}`.
    pub fleet: Value,
    /// SDDC lifecycle services, one per VCF instance.
    pub sddc_lcms: Vec<Value>,
    /// Deployed components (fleet and instance level), `_status`, `_certExpiry`.
    pub components: Vec<Value>,
    pub releases: Vec<Value>,
    pub certificates: Vec<Value>,
    /// Certificate authority configuration, secrets left out.
    pub cas: Vec<Value>,
    pub passwords: Vec<Value>,
    pub policies: Vec<Value>,
    pub groups: Vec<Value>,
    pub group_components: Vec<Value>,
    /// Collectors (analytics nodes and cloud proxies) and their groups.
    pub collectors: Vec<Value>,
    pub collector_groups: Vec<Value>,
    /// Installed solutions (management packs).
    pub solutions: Vec<Value>,
    /// Solution licenses, keys masked.
    pub licenses: Vec<Value>,
    /// Authentication sources, secret properties left out.
    pub auth_sources: Vec<Value>,
    /// Outbound notification plugins, secret settings left out.
    pub outbound: Vec<Value>,
    /// Management policies.
    pub ops_policies: Vec<Value>,
    pub warnings: Vec<String>,
    pub service_calls: u64,
    pub service_bytes: u64,
}

impl Data {
    pub fn counts(&self) -> String {
        format!(
            "{} instances, {} domains, {} components, {} management services, {} certificates, {} password accounts, {} policies, {} inventory resources",
            self.instance_count(),
            self.domains.len(),
            self.components.len(),
            self.services.len(),
            self.certificates.len(),
            self.passwords.len(),
            self.policies.len(),
            self.inventory.len()
        )
    }

    /// VCF instances (one per SDDC Manager): VCF integrations, VCF deployments VCF Operations
    /// monitors and SDDC lifecycle services, counted once each.
    pub fn instance_count(&self) -> usize {
        crate::vcfops::sheets::instance_keys(self).len()
    }

    /// ESX hosts seen (certificates and password accounts of ESX appliances).
    pub fn esx_count(&self) -> usize {
        let mut s = std::collections::BTreeSet::new();
        for x in self.certificates.iter().chain(self.passwords.iter()) {
            if text(x.get("appliance")) == "ESX" {
                s.insert(text(x.get("applianceFqdn")).to_lowercase());
            }
        }
        s.len()
    }
}

/// The Fleet Lifecycle service among the registered management services.
pub fn is_fleet_lcm(s: &Value) -> bool {
    let all = format!("{} {} {}", text(s.get("key")), text(s.get("type")), text(s.get("name"))).to_lowercase().replace(['-', '_'], " ");
    all.contains("fleet") && (all.contains("lcm") || all.contains("lifecycle"))
}

/// The adapter kind of the VMware Cloud Foundation integration.
fn vcf_kind(kinds: &[Value]) -> Option<String> {
    kinds
        .iter()
        .find(|k| text(k.get("key")).eq_ignore_ascii_case("VcfAdapter"))
        .or_else(|| kinds.iter().find(|k| text(k.get("name")).eq_ignore_ascii_case("VMware Cloud Foundation")))
        .map(|k| text(k.get("key")))
}

/// An adapter instance or resource without secrets: password identifiers, certificates, links.
fn clean(mut a: Value) -> Value {
    if let Some(ids) = a.pointer_mut("/resourceKey/resourceIdentifiers").and_then(|x| x.as_array_mut()) {
        ids.retain(|i| text(i.pointer("/identifierType/dataType")) != "PASSWORD" && !secret_key(&text(i.pointer("/identifierType/name"))));
    }
    if let Some(m) = a.as_object_mut() {
        m.remove("adapter-certificates");
        m.remove("links");
        m.remove("credentialInstanceId");
    }
    scrub(&mut a);
    a
}

/// Keys never written: values that are or hold secrets.
pub fn secret_key(k: &str) -> bool {
    let l = k.to_ascii_lowercase();
    l == "password" || l == "secret" || l == "key" || l.contains("privatekey") || l.contains("private_key") || l.contains("token") || l.ends_with("password") && !l.contains("last") || l.contains("passphrase")
}

/// Drops secret keys everywhere in `v`.
pub fn scrub(v: &mut Value) {
    match v {
        Value::Object(m) => {
            m.retain(|k, _| !secret_key(k));
            for x in m.values_mut() {
                scrub(x);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(scrub),
        _ => {}
    }
}

/// Subject and not-after (epoch ms) of the first certificate of a chain.
fn chain_expiry(chain: Option<&Value>) -> (String, Option<i64>) {
    let first = match chain {
        Some(Value::Array(a)) => a.first().map(|x| text(Some(x))),
        Some(Value::String(s)) => Some(s.clone()),
        _ => None,
    };
    match first.as_deref().and_then(cert_info) {
        Some((subject, _, _, not_after)) => (subject, Some(not_after * 1000)),
        None => (String::new(), None),
    }
}

fn resource_name(r: &Value) -> String {
    text(r.pointer("/resourceKey/name"))
}

pub async fn fetch(ops: &Ops, o: &Opts, key: &str, session: &Value) -> anyhow::Result<Data> {
    let mut d = Data::default();
    let mut s = session.clone();
    if let Some(m) = s.as_object_mut() {
        m.remove("token");
    }
    d.session = s;

    // ---------------- VCF Operations itself
    events::phase(key, "VCF Operations");
    d.node_status = ops.value("node status", "/api/deployment/node/status", None).await.unwrap_or(Value::Null);
    d.node_services = ops.value("node services", "/api/deployment/node/services/info", None).await.and_then(|v| v.get("service").and_then(|x| x.as_array()).cloned()).unwrap_or_default();

    // ---------------- VCF Operations configuration: collectors, solutions, licenses,
    // authentication sources, outbound plugins, policies
    let list_of = |v: Option<Value>, keys: &[&str]| -> Vec<Value> {
        let Some(mut v) = v else { return Vec::new() };
        crate::api::clean(&mut v);
        keys.iter().find_map(|k| v.get(*k).and_then(|x| x.as_array()).cloned()).unwrap_or_default()
    };
    d.collectors = list_of(ops.value("collectors", "/api/collectors", None).await, &["collector", "collectors"]);
    d.collector_groups = list_of(ops.value("collector groups", "/api/collectorgroups", None).await, &["collectorGroups", "collectorGroup"]);
    d.solutions = list_of(ops.value("solutions", "/api/solutions", None).await, &["solution", "solutions"]);
    d.licenses = list_of(ops.value("licenses", "/api/deployment/licenses", None).await, &["solutionLicenses", "licenses"]);
    d.auth_sources = list_of(ops.value("authentication sources", "/api/auth/sources", None).await, &["sources", "authSources"])
        .into_iter()
        .map(|mut a| {
            if let Some(Value::Array(props)) = a.get_mut("property") {
                props.retain(|p| !secret_prop(&text(p.get("name"))));
            }
            a
        })
        .collect();
    d.outbound = list_of(ops.value("outbound plugins", "/api/alertplugins", None).await, &["notificationPluginInstances", "pluginInstances"])
        .into_iter()
        .map(|mut a| {
            if let Some(Value::Array(vals)) = a.get_mut("configValues") {
                vals.retain(|p| !secret_prop(&text(p.get("name"))));
            }
            a
        })
        .collect();
    d.ops_policies = list_of(ops.value("policies", "/api/policies", None).await, &["policySummaries", "policies"]);

    // ---------------- management services registered in VCF Operations
    events::phase(key, "management services");
    let services = ops.value("management services", "/api/integrations/services", None).await.and_then(|v| v.get("servicesDetails").and_then(|x| x.as_array()).cloned()).unwrap_or_default();
    for mut sv in services.clone() {
        let (subject, exp) = chain_expiry(sv.get("certificates"));
        if let Some(m) = sv.as_object_mut() {
            m.remove("certificates");
            m.insert("_certSubject".into(), json!(subject));
            m.insert("_certExpiry".into(), json!(exp));
        }
        d.services.push(sv);
    }

    // ---------------- VCF integrations: instances and domains
    events::phase(key, "VCF instances");
    let kinds = ops.value("adapter kinds", "/api/adapterkinds", None).await.and_then(|v| v.get("adapter-kind").and_then(|x| x.as_array()).cloned()).unwrap_or_default();
    d.kinds = kinds.iter().map(|k| (text(k.get("key")), text(k.get("name")))).collect();
    d.monitored = ops.value("adapter instances", "/api/adapters", None).await.and_then(|v| v.get("adapterInstancesInfoDto").and_then(|x| x.as_array()).cloned()).unwrap_or_default().into_iter().map(clean).collect();
    d.vcf_kind = vcf_kind(&kinds).unwrap_or_default();
    ops.log.debug(format!("VMware Cloud Foundation adapter kind: {}", if d.vcf_kind.is_empty() { "none" } else { &d.vcf_kind }));
    // VCF Operations says which adapter instances are VCF integration accounts: ask it for each
    // instance of the VCF adapter kind (every instance when that kind is not known).
    let cands: Vec<Value> = {
        let by_kind: Vec<Value> = d.monitored.iter().filter(|a| !d.vcf_kind.is_empty() && text(a.pointer("/resourceKey/adapterKindKey")).eq_ignore_ascii_case(&d.vcf_kind)).cloned().collect();
        if by_kind.is_empty() { d.monitored.clone() } else { by_kind }
    };
    let probed: Vec<(Value, Got)> = stream::iter(cands)
        .map(|a| async move {
            let id = text(a.get("id"));
            let g = ops.get(&format!("/api/integrations/vcf/{}", crate::vcd::qenc(&id))).await;
            (a, g)
        })
        .buffered(PAR)
        .collect()
        .await;
    for (mut a, g) in probed {
        match g {
            Got::Ok(v) => {
                let mut v = v;
                if let Some(m) = v.as_object_mut() {
                    m.remove("certificates");
                    m.remove("credentialInstanceId");
                }
                scrub(&mut v);
                a["_integration"] = v;
                d.adapters.push(a);
            }
            Got::Denied(_) => ops.denied("VCF integrations"),
            Got::Missing => {}
            // "Only VCF integration account operation is allowed": not a VCF integration
            Got::Failed(e) => ops.log.debug(format!("{} is not a VCF integration: {e}", resource_name(&a))),
        }
    }
    let domain_lists: Vec<(Value, Option<Value>)> = stream::iter(d.adapters.clone())
        .map(|a| async move {
            let id = text(a.get("id"));
            let v = ops.value("VCF domains", &format!("/api/integrations/vcf/{}/domains", crate::vcd::qenc(&id)), None).await;
            (a, v)
        })
        .buffered(PAR)
        .collect()
        .await;
    for (a, v) in domain_lists {
        let Some(v) = v else { continue };
        for (list, state) in [("configuredDomains", "Configured"), ("notConfiguredDomains", "Not configured"), ("removedDomains", "Removed")] {
            for x in v.get(list).and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                d.domains.push(json!({"integration": text(a.get("id")), "integrationName": resource_name(&a), "domainId": text(x.get("domainId")), "vcUrl": text(x.get("vcUrl")), "state": state}));
            }
        }
    }
    if d.adapters.is_empty() && !kinds.is_empty() {
        d.warnings.push("VCF Operations has no VMware Cloud Foundation integration: VCF instances and domains come from what else VCF Operations monitors".into());
    }

    // ---------------- what VCF Operations knows about the fleet: resources and their properties
    events::phase(key, "VCF inventory");
    let inv_kinds: Vec<String> = INVENTORY_KINDS.iter().filter_map(|k| d.kinds.keys().find(|x| x.eq_ignore_ascii_case(k)).cloned()).collect();
    if !inv_kinds.is_empty() {
        let res = ops.query("VCF inventory", "/api/resources/query", &json!({"adapterKind": inv_kinds}), "resourceList").await.unwrap_or_default();
        let ids: Vec<String> = res.iter().map(|r| text(r.get("identifier"))).filter(|s| !s.is_empty()).collect();
        let mut props = properties(ops, "VCF inventory properties", &ids, None).await;
        for r in res {
            let p = props.remove(&text(r.get("identifier"))).unwrap_or_default();
            let mut r = clean(r);
            if let Some(m) = r.as_object_mut() {
                m.insert("_props".into(), Value::Array(p));
            }
            d.inventory.push(r);
        }
        // the parts of each management service on the VCF Services Runtime
        let apps: Vec<(String, String)> = d
            .inventory
            .iter()
            .filter(|r| text(r.pointer("/resourceKey/adapterKindKey")).eq_ignore_ascii_case("VMSP") && VMSP_APPS.iter().any(|k| text(r.pointer("/resourceKey/resourceKindKey")).eq_ignore_ascii_case(k)))
            .map(|r| (text(r.get("identifier")), resource_name(r)))
            .collect();
        let kids: Vec<(String, Option<Value>)> = stream::iter(apps)
            .map(|(id, _)| async move {
                let v = ops.value("management service parts", &format!("/api/resources/{}/relationships/CHILD?pageSize=1000", crate::vcd::qenc(&id)), None).await;
                (id, v)
            })
            .buffered(PAR)
            .collect()
            .await;
        for (id, v) in kids {
            let list: Vec<Value> = v.and_then(|v| v.get("resourceList").and_then(|x| x.as_array()).cloned()).unwrap_or_default().into_iter().map(clean).collect();
            d.vmsp_children.insert(id, list);
        }
    }
    // ESX hosts the vCenter adapters report (versions, cluster, state)
    if let Some(vk) = d.kinds.keys().find(|k| k.as_str() == "VMWARE").cloned() {
        let hs = ops.query("ESX hosts", "/api/resources/query", &json!({"adapterKind": [vk], "resourceKind": ["HostSystem"]}), "resourceList").await.unwrap_or_default();
        let ids: Vec<String> = hs.iter().map(|r| text(r.get("identifier"))).filter(|s| !s.is_empty()).collect();
        let mut props = properties(ops, "ESX host properties", &ids, Some(HOST_PROPS)).await;
        for r in hs {
            let p = props.remove(&text(r.get("identifier"))).unwrap_or_default();
            let mut r = clean(r);
            r["_props"] = Value::Array(p);
            d.hosts.push(r);
        }
    }
    // appliance nodes: VCF Operations, NSX Manager, Avi controllers
    for (ak, rks) in NODE_KINDS {
        let Some(k) = d.kinds.keys().find(|x| x.eq_ignore_ascii_case(ak)).cloned() else { continue };
        let ns = ops.query("appliance nodes", "/api/resources/query", &json!({"adapterKind": [k], "resourceKind": rks}), "resourceList").await.unwrap_or_default();
        let ids: Vec<String> = ns.iter().map(|r| text(r.get("identifier"))).filter(|s| !s.is_empty()).collect();
        let mut props = properties(ops, "appliance node properties", &ids, Some(NODE_PROPS)).await;
        for r in ns {
            let p = props.remove(&text(r.get("identifier"))).unwrap_or_default();
            let mut r = clean(r);
            r["_props"] = Value::Array(p);
            d.nodes.push(r);
        }
    }

    // ---------------- Fleet Lifecycle (token exchange)
    events::phase(key, "Fleet Lifecycle");
    match services.iter().find(|s| is_fleet_lcm(s)) {
        None => {
            if !services.is_empty() || ops.denied.lock().expect("lock").is_empty() {
                d.warnings.push("no Fleet Lifecycle service is registered in VCF Operations: components and versions come from VCF Operations only (no release versions or SDDC lifecycle details)".into());
            }
        }
        Some(sv) => {
            let skey = text(sv.get("key"));
            match ops.exchange(std::slice::from_ref(&skey)).await {
                None => d.warnings.push("the token exchange for Fleet Lifecycle failed: components and versions come from VCF Operations only (no release versions or SDDC lifecycle details)".into()),
                Some((jwt, details)) => {
                    let det = details.iter().find(|x| text(x.get("key")) == skey).cloned().unwrap_or_else(|| sv.clone());
                    match Service::new(&det, jwt, o) {
                        Err(e) => d.warnings.push(format!("Fleet Lifecycle: {e:#}")),
                        Ok(f) => {
                            read_fleet(ops, &f, &mut d, &det).await;
                            d.service_calls = f.calls.load(Ordering::Relaxed);
                            d.service_bytes = f.bytes.load(Ordering::Relaxed);
                        }
                    }
                }
            }
        }
    }

    // ---------------- certificates
    events::phase(key, "certificates");
    d.certificates = ops.query("fleet certificates", "/api/fleet-management/certificate-management/certificates/query", &json!({}), "vcfCertificateModels").await.unwrap_or_default();
    for c in d.certificates.iter_mut() {
        scrub(c);
    }
    if let Some(v) = ops.value("certificate authorities", "/api/fleet-management/certificate-management/certificate-authorities", None).await {
        if let Some(m) = v.get("microsoftCertificateAuthoritySpec").filter(|x| !text(x.get("serverUrl")).is_empty()) {
            d.cas.push(json!({
                "type": "Microsoft CA", "serverUrl": text(m.get("serverUrl")), "templateName": text(m.get("templateName")), "authMode": text(m.get("authMode")),
                "clientCn": text(m.pointer("/clientCertificate/commonName")), "clientExpiry": m.pointer("/clientCertificate/expiryDate"), "clientThumbprint": text(m.pointer("/clientCertificate/thumbPrint")),
            }));
        }
        if let Some(m) = v.get("openSSLCertificateAuthoritySpec").filter(|x| !text(x.get("commonName")).is_empty()) {
            d.cas.push(json!({
                "type": "OpenSSL CA", "commonName": text(m.get("commonName")), "organization": text(m.get("organization")), "organizationUnit": text(m.get("organizationUnit")),
                "locality": text(m.get("locality")), "state": text(m.get("state")), "country": text(m.get("country")),
            }));
        }
    }

    // ---------------- passwords (accounts and their state; never the values)
    events::phase(key, "passwords");
    d.passwords = ops.query("fleet password accounts", "/api/fleet-management/password-management/accounts/query", &json!({}), "vcfPasswordAccounts").await.unwrap_or_default();
    for p in d.passwords.iter_mut() {
        scrub(p);
    }
    d.policies = ops.query("password policies", "/api/fleet-management/password-policies/query", &json!({}), "policies").await.unwrap_or_default();
    d.groups = ops.query("password policy compliance", "/api/fleet-management/password-policies/component-groups/query", &json!({"componentGroups": ["FLEET", "MANAGEMENT", "INSTANCE"]}), "results").await.unwrap_or_default();
    d.group_components = ops.query("password policy compliance per component", "/api/fleet-management/password-policies/component-groups/components/query", &json!({"componentGroups": ["FLEET", "MANAGEMENT", "INSTANCE"]}), "results").await.unwrap_or_default();
    Ok(d)
}

async fn read_fleet(ops: &Ops, f: &Service, d: &mut Data, det: &Value) {
    // Health first: when Fleet Lifecycle cannot be reached at all, nothing else will answer.
    let health = match f.get("/v1/health").await {
        Got::Ok(v) => v,
        Got::Denied(s) => {
            ops.denied(&format!("Fleet Lifecycle (HTTP {s})"));
            return;
        }
        Got::Missing => Value::Null,
        Got::Failed(e) => {
            d.warnings.push(format!("Fleet Lifecycle at {} did not answer ({e}): deployed components and versions come from VCF Operations only", f.base));
            return;
        }
    };
    // Each read on its own: one failing service of Fleet Lifecycle must not hide the others.
    let mut errs: Vec<(String, String)> = Vec::new();
    let system = match f.get("/v1/system").await {
        Got::Ok(v) => v,
        Got::Denied(s) => {
            ops.denied(&format!("Fleet Lifecycle system (HTTP {s})"));
            Value::Null
        }
        Got::Missing => Value::Null,
        Got::Failed(e) => {
            errs.push(("versions".into(), e));
            Value::Null
        }
    };
    let (subject, exp) = chain_expiry(det.get("certificates"));
    d.fleet = json!({"address": f.base, "name": text(det.get("name")), "version": text(det.get("version")), "system": system, "health": health, "_certSubject": subject, "_certExpiry": exp});
    d.sddc_lcms = f.list(ops, "SDDC lifecycle services", "/v1/sddc-lcms", "sddcLcms").await.unwrap_or_else(|e| {
        errs.push(("SDDC lifecycle services".into(), e));
        Vec::new()
    });
    for x in d.sddc_lcms.iter_mut() {
        for (k, path) in [("_groupCertExpiry", "/sddcGroupCertificate"), ("_depotCertExpiry", "/fleetDepot/certificate")] {
            let (_, e) = chain_expiry(x.pointer(path));
            x[k] = json!(e);
        }
        if let Some(m) = x.as_object_mut() {
            m.remove("sddcGroupCertificate");
        }
        if let Some(fd) = x.get_mut("fleetDepot").and_then(|v| v.as_object_mut()) {
            fd.remove("certificate");
        }
        for v in x.get_mut("vspClusters").and_then(|v| v.as_array_mut()).into_iter().flatten() {
            if let Some(m) = v.as_object_mut() {
                m.remove("certificate");
            }
        }
        if let Some(st) = x.pointer_mut("/backupConfig/storage") {
            *st = json!(st.as_object().map(|m| m.keys().cloned().collect::<Vec<_>>().join(", ")).unwrap_or_default());
        }
        scrub(x);
    }
    let mut comps = f.list(ops, "deployed components", "/v1/components?includeAllComponents=true", "components").await.unwrap_or_else(|e| {
        errs.push(("deployed components".into(), e));
        Vec::new()
    });
    let ids: Vec<String> = comps.iter().map(|c| text(c.get("id"))).filter(|s| !s.is_empty()).collect();
    let mut status: HashMap<String, String> = HashMap::new();
    for chunk in ids.chunks(100) {
        if let Got::Ok(v) = f.post("/v1/components/status", &json!({"componentIds": chunk})).await {
            for s in v.get("componentStatuses").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                status.insert(text(s.get("id")), text(s.get("status")));
            }
        }
    }
    for c in comps.iter_mut() {
        let (_, e) = chain_expiry(c.get("certificate"));
        let st = status.get(&text(c.get("id"))).cloned().unwrap_or_default();
        if let Some(m) = c.as_object_mut() {
            m.remove("certificate");
            m.insert("_certExpiry".into(), json!(e));
            m.insert("_status".into(), json!(st));
        }
        if let Some(m) = c.get_mut("vspCluster").and_then(|v| v.as_object_mut()) {
            m.remove("certificate");
        }
        scrub(c);
    }
    d.components = comps;
    d.releases = f.list(ops, "release versions", "/v1/release-versions", "elements").await.unwrap_or_else(|e| {
        errs.push(("release versions".into(), e));
        Vec::new()
    });
    if !errs.is_empty() {
        d.warnings.push(format!(
            "Fleet Lifecycle at {} answered with errors, so what it would add comes from VCF Operations only: {}",
            f.base,
            errs.iter().map(|(w, e)| format!("{w}: {e}")).collect::<Vec<_>>().join("; ")
        ));
        d.fleet_errors = errs;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_and_kinds() {
        let mut v = json!({"userName": "root", "password": "x", "lastPasswordUpdateTimestamp": 1, "passwordAccountKey": "k", "nested": [{"secret": "s", "privateKey": "p", "ok": 1}], "jwtToken": "t", "passwordExpirationDays": 90});
        scrub(&mut v);
        assert_eq!(v, json!({"userName": "root", "lastPasswordUpdateTimestamp": 1, "passwordAccountKey": "k", "nested": [{"ok": 1}], "passwordExpirationDays": 90}));
        assert!(is_fleet_lcm(&json!({"key": "fleet-lcm", "name": "Fleet Lifecycle"})));
        assert!(is_fleet_lcm(&json!({"type": "VCF_FLEET_LCM"})));
        assert!(!is_fleet_lcm(&json!({"key": "sddc-lcm", "name": "SDDC Lifecycle"})));
        let kinds = vec![json!({"key": "VMWARE", "name": "vCenter Adapter"}), json!({"key": "VcfAdapter", "name": "VMware Cloud Foundation"})];
        assert_eq!(vcf_kind(&kinds).as_deref(), Some("VcfAdapter"));
        let kinds = vec![json!({"key": "X1", "name": "VCF Operations for networks"}), json!({"key": "CF", "name": "VMware Cloud Foundation"})];
        assert_eq!(vcf_kind(&kinds).as_deref(), Some("CF"));
    }
}
