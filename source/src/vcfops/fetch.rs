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
/// Resources asked per properties request.
const PROPS_BATCH: usize = 50;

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
    /// VCF integrations (adapter instances), password identifiers left out.
    pub adapters: Vec<Value>,
    /// `{integration, integrationName, domainId, vcUrl, state}`.
    pub domains: Vec<Value>,
    /// Resources of the VCF adapter kind, `_props` = [{name, value}].
    pub inventory: Vec<Value>,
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

    /// VCF instances: SDDC lifecycle services, or VCF integrations when Fleet Lifecycle was not read.
    pub fn instance_count(&self) -> usize {
        if self.sddc_lcms.is_empty() { self.adapters.len() } else { self.sddc_lcms.len().max(self.adapters.len()) }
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
    let known = ["vcfadapter", "vmware_infra_management"];
    kinds
        .iter()
        .find(|k| known.contains(&text(k.get("key")).to_lowercase().as_str()))
        .or_else(|| {
            kinds.iter().find(|k| {
                let n = text(k.get("name")).to_lowercase();
                n.contains("cloud foundation") && !["operations", "automation", "network", "log"].iter().any(|x| n.contains(x))
            })
        })
        .map(|k| text(k.get("key")))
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
    match vcf_kind(&kinds) {
        Some(k) => {
            ops.log.debug(format!("VMware Cloud Foundation adapter kind: {k}"));
            d.vcf_kind = k.clone();
            let adapters = ops.value("VCF integrations", &format!("/api/adapters?adapterKindKey={}", crate::vcd::qenc(&k)), None).await.and_then(|v| v.get("adapterInstancesInfoDto").and_then(|x| x.as_array()).cloned()).unwrap_or_default();
            for mut a in adapters {
                if let Some(ids) = a.pointer_mut("/resourceKey/resourceIdentifiers").and_then(|x| x.as_array_mut()) {
                    ids.retain(|i| text(i.pointer("/identifierType/dataType")) != "PASSWORD" && !secret_key(&text(i.pointer("/identifierType/name"))));
                }
                if let Some(m) = a.as_object_mut() {
                    m.remove("adapter-certificates");
                    m.remove("links");
                }
                scrub(&mut a);
                d.adapters.push(a);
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
            // Resources the VCF integration reports, with their properties.
            let res = ops.query("VCF inventory", "/api/resources/query", &json!({"adapterKind": [k]}), "resourceList").await.unwrap_or_default();
            let mut props: HashMap<String, Vec<Value>> = HashMap::new();
            let ids: Vec<String> = res.iter().map(|r| text(r.get("identifier"))).filter(|s| !s.is_empty()).collect();
            let batches: Vec<Vec<String>> = ids.chunks(PROPS_BATCH).map(|c| c.to_vec()).collect();
            let got: Vec<Option<Value>> = stream::iter(batches)
                .map(|b| async move {
                    let q = b.iter().map(|i| format!("resourceId={}", crate::vcd::qenc(i))).collect::<Vec<_>>().join("&");
                    ops.value("VCF inventory properties", &format!("/api/resources/properties?{q}"), None).await
                })
                .buffered(PAR)
                .collect()
                .await;
            for v in got.into_iter().flatten() {
                for rp in v.get("resourcePropertiesList").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                    let list: Vec<Value> = rp.get("property").and_then(|x| x.as_array()).cloned().unwrap_or_default().into_iter().filter(|p| !secret_key(&text(p.get("name"))) && !text(p.get("name")).to_lowercase().contains("password")).collect();
                    props.insert(text(rp.get("resourceId")), list);
                }
            }
            for mut r in res {
                if let Some(ids) = r.pointer_mut("/resourceKey/resourceIdentifiers").and_then(|x| x.as_array_mut()) {
                    ids.retain(|i| text(i.pointer("/identifierType/dataType")) != "PASSWORD" && !secret_key(&text(i.pointer("/identifierType/name"))));
                }
                let p = props.remove(&text(r.get("identifier"))).unwrap_or_default();
                if let Some(m) = r.as_object_mut() {
                    m.remove("links");
                    m.insert("_props".into(), Value::Array(p));
                }
                d.inventory.push(r);
            }
        }
        None => {
            if !kinds.is_empty() {
                d.warnings.push("VCF Operations has no VMware Cloud Foundation integration: VCF instances come from Fleet Lifecycle only, without domains".into());
            }
        }
    }

    // ---------------- Fleet Lifecycle (token exchange)
    events::phase(key, "Fleet Lifecycle");
    match services.iter().find(|s| is_fleet_lcm(s)) {
        None => {
            if !services.is_empty() || ops.denied.lock().expect("lock").is_empty() {
                d.warnings.push("no Fleet Lifecycle service is registered in VCF Operations: deployed components, versions and VCF instance lifecycle details are not collected".into());
            }
        }
        Some(sv) => {
            let skey = text(sv.get("key"));
            match ops.exchange(std::slice::from_ref(&skey)).await {
                None => d.warnings.push("the token exchange for Fleet Lifecycle failed: deployed components and versions are not collected".into()),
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
        if let Some(m) = v.get("microsoftCertificateAuthoritySpec").filter(|x| x.is_object()) {
            d.cas.push(json!({
                "type": "Microsoft CA", "serverUrl": text(m.get("serverUrl")), "templateName": text(m.get("templateName")), "authMode": text(m.get("authMode")),
                "clientCn": text(m.pointer("/clientCertificate/commonName")), "clientExpiry": m.pointer("/clientCertificate/expiryDate"), "clientThumbprint": text(m.pointer("/clientCertificate/thumbPrint")),
            }));
        }
        if let Some(m) = v.get("openSSLCertificateAuthoritySpec").filter(|x| x.is_object()) {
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
    let system = match f.get("/v1/system").await {
        Got::Ok(v) => v,
        Got::Denied(s) => {
            ops.denied(&format!("Fleet Lifecycle (HTTP {s})"));
            return;
        }
        Got::Missing => Value::Null,
        Got::Failed(e) => {
            d.warnings.push(format!("Fleet Lifecycle at {} did not answer: {e}", f.base));
            return;
        }
    };
    let health = match f.get("/v1/health").await {
        Got::Ok(v) => v,
        _ => Value::Null,
    };
    let (subject, exp) = chain_expiry(det.get("certificates"));
    d.fleet = json!({"address": f.base, "name": text(det.get("name")), "version": text(det.get("version")), "system": system, "health": health, "_certSubject": subject, "_certExpiry": exp});
    d.sddc_lcms = f.list(ops, "SDDC lifecycle services", "/v1/sddc-lcms", "sddcLcms").await.unwrap_or_default();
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
    let mut comps = f.list(ops, "deployed components", "/v1/components?includeAllComponents=true", "components").await.unwrap_or_default();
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
    d.releases = f.list(ops, "release versions", "/v1/release-versions", "elements").await.unwrap_or_default();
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
