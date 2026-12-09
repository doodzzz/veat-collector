//! Reads everything the Cloud Director workbook shows: provider objects first, then the
//! tenants (organizations, VDCs, networking and its services, vApps and VMs, catalogs, users).

use super::{path_of, uuid_of, Vcd, API_10_4};
use crate::events;
use futures::stream::{self, StreamExt};
use serde_json::{json, Value};

/// Parallel requests for per-object reads (org settings, VDCs, edge gateway services, VMs).
const PAR: usize = 8;

#[derive(Default)]
pub struct Data {
    pub session: Value,
    // provider
    pub cells: Vec<Value>,
    pub vcenters: Vec<Value>,
    pub nsx: Vec<Value>,
    pub pvdcs: Vec<Value>,
    pub pvdc_sp: Vec<Value>,
    pub hosts: Vec<Value>,
    pub datastores: Vec<Value>,
    pub net_pools: Vec<Value>,
    pub ext_nets: Vec<Value>,
    pub ip_spaces: Vec<Value>,
    pub edge_clusters: Vec<Value>,
    pub compute_policies: Vec<Value>,
    pub global_roles: Vec<Value>,
    pub rights_bundles: Vec<Value>,
    pub certs: Vec<Value>,
    pub plugins: Vec<Value>,
    /// {area, setting, value}
    pub settings: Vec<Value>,
    // tenants
    /// CloudAPI org with `_admin` (legacy AdminOrg).
    pub orgs: Vec<Value>,
    /// {org, area, setting, value}
    pub org_settings: Vec<Value>,
    /// Query record with `_admin` (legacy AdminVdc).
    pub org_vdcs: Vec<Value>,
    pub vdc_sp: Vec<Value>,
    /// {policy, vdc}
    pub vdc_policies: Vec<Value>,
    pub vdc_groups: Vec<Value>,
    /// Edge gateway with `_bgp`, `_bgpNeighbors`, `_dns`, `_dhcp`, `_lb`.
    pub edges: Vec<Value>,
    /// {edge, rule}
    pub nat: Vec<Value>,
    /// {edge, category, rule}
    pub fw: Vec<Value>,
    /// {group, rule}
    pub dfw: Vec<Value>,
    pub fw_groups: Vec<Value>,
    pub app_profiles: Vec<Value>,
    /// {edge, tunnel}
    pub ipsec: Vec<Value>,
    /// {edge, route}
    pub routes: Vec<Value>,
    /// {edge, vs}
    pub lb_vs: Vec<Value>,
    /// {edge, pool}
    pub lb_pools: Vec<Value>,
    pub org_nets: Vec<Value>,
    pub vapps: Vec<Value>,
    /// Query record with `_d` (the VM itself: hardware, NICs, disks, policies).
    pub vms: Vec<Value>,
    pub templates: Vec<Value>,
    pub media: Vec<Value>,
    pub catalogs: Vec<Value>,
    pub named_disks: Vec<Value>,
    /// {org, user}
    pub users: Vec<Value>,
    pub groups: Vec<Value>,
    /// {org, role}
    pub roles: Vec<Value>,
    pub warnings: Vec<String>,
}

impl Data {
    pub fn counts(&self) -> String {
        format!(
            "{} cell(s), {} vCenter(s), {} provider VDC(s), {} organization(s), {} org VDC(s), {} edge gateway(s), {} network(s), {} vApp(s), {} VM(s)",
            self.cells.len(),
            self.vcenters.len(),
            self.pvdcs.len(),
            self.orgs.len(),
            self.org_vdcs.len(),
            self.edges.len(),
            self.org_nets.len(),
            self.vapps.len(),
            self.vms.len()
        )
    }

    /// "VMware Cloud Director 10.6.0.24073226 (API 39.0)"
    pub fn product_version(&self) -> String {
        let v = self.cells.iter().filter_map(|c| c.get("version").and_then(|x| x.as_str())).max().unwrap_or("");
        let api = self.session.get("_apiVersion").and_then(|x| x.as_str()).unwrap_or("");
        format!("VMware Cloud Director {v} (API {api})").replace("  ", " ")
    }
}

pub fn with(mut v: Value, k: &str, x: Value) -> Value {
    if let Some(o) = v.as_object_mut() {
        o.insert(k.to_string(), x);
    }
    v
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("")
}

/// A JSON object flattened into {area, setting, value} rows; secrets never leave.
pub fn flatten(area: &str, v: &Value, extra: &Value, out: &mut Vec<Value>) {
    fn walk(prefix: &str, v: &Value, rows: &mut Vec<(String, Value)>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    if matches!(k.as_str(), "link" | "href" | "type" | "otherAttributes" | "vCloudExtension" | "_type") {
                        continue;
                    }
                    let low = k.to_ascii_lowercase();
                    if low.contains("password") || low.contains("secret") || low.contains("privatekey") || low.contains("token") || low == "key" {
                        continue;
                    }
                    let p = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                    walk(&p, x, rows);
                }
            }
            Value::Array(a) => {
                if a.iter().all(|x| !x.is_object() && !x.is_array()) {
                    let t: Vec<String> = a.iter().map(|x| x.as_str().map(String::from).unwrap_or_else(|| x.to_string())).collect();
                    rows.push((prefix.to_string(), Value::String(t.join(", "))));
                } else {
                    for (i, x) in a.iter().enumerate() {
                        walk(&format!("{prefix}[{i}]"), x, rows);
                    }
                }
            }
            Value::Null => {}
            other => rows.push((prefix.to_string(), other.clone())),
        }
    }
    let mut rows = Vec::new();
    walk("", v, &mut rows);
    for (k, x) in rows {
        let mut r = json!({"area": area, "setting": k, "value": x});
        if let (Some(o), Some(e)) = (r.as_object_mut(), extra.as_object()) {
            for (a, b) in e {
                o.insert(a.clone(), b.clone());
            }
        }
        out.push(r);
    }
}

fn arr(v: Option<Value>, key: &str) -> Vec<Value> {
    match v {
        Some(Value::Array(a)) => a,
        Some(o) => o.get(key).and_then(|x| x.as_array()).cloned().unwrap_or_default(),
        None => Vec::new(),
    }
}

/// Reads everything. `key` names the source in progress events.
pub async fn fetch(v: &Vcd, key: &str, session: &Value) -> anyhow::Result<Data> {
    let mut d = Data { session: with(session.clone(), "_apiVersion", json!(v.version)), ..Default::default() };

    // ---------------------------------------------------------------- provider
    events::phase(key, "provider");
    d.cells = v.query("cell", None).await;
    d.vcenters = v.query("virtualCenter", None).await;
    d.nsx = arr(v.value("NSX Managers", "/api/admin/extension/nsxtManagers", None).await, "nsxTManager");
    d.pvdcs = v.query("providerVdc", None).await;
    d.pvdc_sp = v.query("providerVdcStorageProfile", None).await;
    d.hosts = v.query("host", None).await;
    d.datastores = v.query("datastore", None).await;
    d.net_pools = v.list("network pools", "/cloudapi/1.0.0/networkPools/networkPoolSummaries", None).await;
    d.ext_nets = v.list("external networks", "/cloudapi/1.0.0/externalNetworks", None).await;
    if v.at_least(API_10_4) {
        d.ip_spaces = v.list("IP Spaces", "/cloudapi/1.0.0/ipSpaces/summaries", None).await;
        if d.ip_spaces.is_empty() {
            d.ip_spaces = v.list("IP Spaces", "/cloudapi/1.0.0/ipSpaces", None).await;
        }
    }
    d.edge_clusters = v.list("edge clusters", "/cloudapi/1.0.0/edgeClusters", None).await;

    let policies = v.list("VM policies", "/cloudapi/2.0.0/vdcComputePolicies", None).await;
    let with_vdcs: Vec<(Value, Vec<Value>)> = stream::iter(policies)
        .map(|p| async move {
            let id = s(&p, "id").to_string();
            let vdcs = arr(v.value("VM policy VDCs", &format!("/cloudapi/2.0.0/vdcComputePolicies/{id}/vdcs"), None).await, "values");
            (p, vdcs)
        })
        .buffered(PAR)
        .collect()
        .await;
    for (p, vdcs) in with_vdcs {
        for x in &vdcs {
            d.vdc_policies.push(json!({"policy": p, "vdc": x}));
        }
        d.compute_policies.push(with(p, "_vdcCount", json!(vdcs.len())));
    }

    for (what, path, target) in [("global roles", "/cloudapi/1.0.0/globalRoles", 0), ("rights bundles", "/cloudapi/1.0.0/rightsBundles", 1)] {
        let items = v.list(what, path, None).await;
        let full: Vec<Value> = stream::iter(items)
            .map(|r| async move {
                let id = s(&r, "id").to_string();
                let tenants = v.list(what, &format!("{path}/{id}/tenants"), None).await;
                let names: Vec<String> = tenants.iter().map(|t| s(t, "name").to_string()).collect();
                with(r, "_tenants", json!(names.join(", ")))
            })
            .buffered(PAR)
            .collect()
            .await;
        if target == 0 {
            d.global_roles = full;
        } else {
            d.rights_bundles = full;
        }
    }
    d.certs = v.list("certificates", "/cloudapi/1.0.0/ssl/certificateLibrary", None).await;
    d.plugins = arr(v.value("UI plugins", "/cloudapi/extensions/ui", None).await, "values");
    for (area, path) in [
        ("General", "/api/admin/extension/settings/general"),
        ("LDAP", "/api/admin/extension/settings/ldapSettings"),
        ("Email", "/api/admin/extension/settings/email"),
    ] {
        if let Some(x) = v.value(&format!("{area} settings"), path, None).await {
            flatten(area, &x, &Value::Null, &mut d.settings);
        }
    }
    for r in v.list("roles", "/cloudapi/1.0.0/roles", None).await {
        d.roles.push(json!({"org": "System", "role": r}));
    }
    for u in v.list("users", "/cloudapi/1.0.0/users", None).await {
        d.users.push(json!({"org": "System", "user": u}));
    }

    // ---------------------------------------------------------------- organizations
    events::phase(key, "tenants");
    let orgs: Vec<Value> = v.list("organizations", "/cloudapi/1.0.0/orgs", None).await.into_iter().filter(|o| s(o, "name") != "System").collect();
    let per_org: Vec<(Value, Vec<Value>, Vec<Value>)> = stream::iter(orgs)
        .map(|o| async move {
            let uuid = uuid_of(s(&o, "id"));
            let admin = v.value("organization settings", &format!("/api/admin/org/{uuid}"), None).await.unwrap_or(Value::Null);
            let users = v.list("users", "/cloudapi/1.0.0/users", Some(&uuid)).await;
            let roles = v.list("roles", "/cloudapi/1.0.0/roles", Some(&uuid)).await;
            (with(o, "_admin", admin), users, roles)
        })
        .buffered(PAR)
        .collect()
        .await;
    for (o, users, roles) in per_org {
        let name = s(&o, "name").to_string();
        if let Some(st) = o.pointer("/_admin/settings") {
            flatten("Settings", st, &json!({"org": name}), &mut d.org_settings);
        }
        for u in users {
            d.users.push(json!({"org": name, "user": u}));
        }
        for r in roles {
            d.roles.push(json!({"org": name, "role": r}));
        }
        d.orgs.push(o);
    }

    // ---------------------------------------------------------------- VDCs
    let vdcs = v.query("adminOrgVdc", None).await;
    d.org_vdcs = stream::iter(vdcs)
        .map(|r| async move {
            // The admin view (guarantees, vCPU speed, quotas) whatever the record's href points at.
            let id = uuid_of(s(&r, "href"));
            let admin = if id.is_empty() { Value::Null } else { v.value("org VDC", &format!("/api/admin/vdc/{id}"), None).await.unwrap_or(Value::Null) };
            with(r, "_admin", admin)
        })
        .buffered(PAR)
        .collect()
        .await;
    d.vdc_sp = v.query("adminOrgVdcStorageProfile", None).await;
    d.vdc_groups = v.list("VDC groups", "/cloudapi/1.0.0/vdcGroups", None).await;

    // ---------------------------------------------------------------- networking
    events::phase(key, "networking");
    d.org_nets = v.list("org VDC networks", "/cloudapi/1.0.0/orgVdcNetworks", None).await;
    d.fw_groups = v.list("firewall groups", "/cloudapi/1.0.0/firewallGroups/summaries", None).await;
    for scope in ["TENANT", "PROVIDER"] {
        let f = super::qenc(&format!("scope=={scope}"));
        d.app_profiles.extend(v.list("application port profiles", &format!("/cloudapi/1.0.0/applicationPortProfiles?filter={f}"), None).await);
    }
    let groups = d.vdc_groups.clone();
    let dfw: Vec<Vec<Value>> = stream::iter(groups.into_iter().filter(|g| g.get("dfwEnabled").and_then(|x| x.as_bool()) == Some(true)))
        .map(|g| async move {
            let id = s(&g, "id").to_string();
            let rules = arr(v.value("distributed firewall", &format!("/cloudapi/1.0.0/vdcGroups/{id}/dfwPolicies/default/rules"), None).await, "values");
            let gref = json!({"name": s(&g, "name"), "id": id, "org": g.get("orgId").cloned().unwrap_or(Value::Null)});
            rules.into_iter().enumerate().map(|(i, r)| json!({"group": gref, "seq": i + 1, "rule": r})).collect::<Vec<_>>()
        })
        .buffered(PAR)
        .collect()
        .await;
    d.dfw = dfw.into_iter().flatten().collect();

    let edges = v.list("edge gateways", "/cloudapi/1.0.0/edgeGateways", None).await;
    let new_nat = v.at_least((38, 0));
    let per_edge: Vec<EdgeOut> = stream::iter(edges)
        .map(|e| async move { edge_services(v, e, new_nat).await })
        .buffered(PAR)
        .collect()
        .await;
    for x in per_edge {
        d.nat.extend(x.nat);
        d.fw.extend(x.fw);
        d.ipsec.extend(x.ipsec);
        d.routes.extend(x.routes);
        d.lb_vs.extend(x.lb_vs);
        d.lb_pools.extend(x.lb_pools);
        d.edges.push(x.edge);
    }

    // ---------------------------------------------------------------- vApps, VMs, catalogs
    events::phase(key, "vms");
    d.vapps = v.query("adminVApp", None).await;
    let vms = v.query("adminVM", Some("isVAppTemplate==false")).await;
    let total = vms.len();
    let done = std::sync::atomic::AtomicUsize::new(0);
    let done = &done;
    d.vms = stream::iter(vms)
        .map(|r| async move {
            let path = path_of(s(&r, "href"));
            let detail = if path.len() > 1 { v.value("VM details", &path, None).await.unwrap_or(Value::Null) } else { Value::Null };
            let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            if n.is_multiple_of(50) || n == total {
                events::progress(key, "vms", n, total);
            }
            with(r, "_d", detail)
        })
        .buffered(PAR)
        .collect()
        .await;
    d.templates = v.query("adminVAppTemplate", None).await;
    d.media = v.query("adminMedia", None).await;
    d.catalogs = v.query("adminCatalog", None).await;
    d.named_disks = v.query("adminDisk", None).await;
    d.groups = v.query("adminGroup", None).await;
    if events::cancelled() {
        return Err(events::Cancelled.into());
    }
    Ok(d)
}

struct EdgeOut {
    edge: Value,
    nat: Vec<Value>,
    fw: Vec<Value>,
    ipsec: Vec<Value>,
    routes: Vec<Value>,
    lb_vs: Vec<Value>,
    lb_pools: Vec<Value>,
}

/// The services of one edge gateway (each read is optional: a service that is not configured
/// simply has no rows).
async fn edge_services(v: &Vcd, e: Value, new_nat: bool) -> EdgeOut {
    let id = s(&e, "id").to_string();
    let base = format!("/cloudapi/1.0.0/edgeGateways/{id}");
    let eref = json!({
        "name": s(&e, "name"),
        "id": id,
        "org": e.pointer("/orgRef/name").cloned().unwrap_or(Value::Null),
        "owner": e.pointer("/ownerRef/name").or_else(|| e.pointer("/orgVdc/name")).cloned().unwrap_or(Value::Null),
    });
    let mut nat = if new_nat { v.list("NAT rules", &format!("/cloudapi/2.0.0/edgeGateways/{id}/nat/rules"), None).await } else { Vec::new() };
    if nat.is_empty() {
        nat = v.list("NAT rules", &format!("{base}/nat/rules"), None).await;
    }
    let fwv = v.value("edge firewall", &format!("{base}/firewall/rules"), None).await;
    let mut fw = Vec::new();
    if let Some(f) = fwv {
        // Evaluation order: system rules, then the tenant's rules, then the default rule.
        let mut seq = 0;
        for (cat, k) in [("System", "systemRules"), ("User", "userDefinedRules"), ("Default", "defaultRules")] {
            for r in f.get(k).and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                seq += 1;
                fw.push(json!({"edge": eref, "category": cat, "seq": seq, "rule": r}));
            }
        }
    }
    let ipsec = v.list("IPsec VPN", &format!("{base}/ipsec/tunnels"), None).await;
    let routes = v.list("static routes", &format!("{base}/routing/staticRoutes"), None).await;
    let bgp = v.value("BGP", &format!("{base}/routing/bgp"), None).await.unwrap_or(Value::Null);
    let neighbors = if bgp.get("enabled").and_then(|x| x.as_bool()) == Some(true) {
        v.list("BGP neighbors", &format!("{base}/routing/bgp/neighbors"), None).await
    } else {
        Vec::new()
    };
    let dns = v.value("DNS forwarder", &format!("{base}/dns"), None).await.unwrap_or(Value::Null);
    let dhcp = v.value("DHCP forwarder", &format!("{base}/dhcpForwarder"), None).await.unwrap_or(Value::Null);
    let lb = v.value("load balancer", &format!("{base}/loadBalancer"), None).await.unwrap_or(Value::Null);
    let (lb_vs, lb_pools) = if lb.get("enabled").and_then(|x| x.as_bool()) == Some(true) {
        (
            v.list("load balancer virtual services", &format!("{base}/loadBalancer/virtualServiceSummaries"), None).await,
            v.list("load balancer pools", &format!("{base}/loadBalancer/poolSummaries"), None).await,
        )
    } else {
        (Vec::new(), Vec::new())
    };
    let wrap = |k: &str, items: Vec<Value>| items.into_iter().map(|x| json!({"edge": eref, k: x})).collect::<Vec<_>>();
    let mut edge = with(e, "_bgp", bgp);
    edge = with(edge, "_bgpNeighbors", json!(neighbors.len()));
    edge = with(edge, "_dns", dns);
    edge = with(edge, "_dhcp", dhcp);
    edge = with(edge, "_lb", lb);
    edge = with(edge, "_natCount", json!(nat.len()));
    edge = with(edge, "_fwCount", json!(fw.iter().filter(|r| r["category"] == "User").count()));
    edge = with(edge, "_ipsecCount", json!(ipsec.len()));
    EdgeOut {
        edge,
        nat: wrap("rule", nat),
        fw,
        ipsec: wrap("tunnel", ipsec),
        routes: wrap("route", routes),
        lb_vs: wrap("vs", lb_vs),
        lb_pools: wrap("pool", lb_pools),
    }
}
