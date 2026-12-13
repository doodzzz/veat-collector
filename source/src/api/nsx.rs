//! NSX Manager (`collect --source nsx`, NSX 4.x and VCF 9 NSX): the manager cluster and its
//! settings, compute managers, the fabric (transport zones, uplink and transport node
//! profiles, host and edge transport nodes, edge clusters, IP pools), routing (tier-0 and
//! tier-1 gateways, interfaces, BGP, static routes), segments, the VPC model (projects, VPCs,
//! subnets, transit gateways, external connections, IP blocks, connectivity profiles),
//! security (distributed and gateway firewall, groups, NAT), certificates, licenses, role
//! bindings, identity sources, backups and open alarms.
//!
//! Sign-in: a session (`POST /api/session/create`, cookie plus X-XSRF-TOKEN); the Auditor role
//! reads everything collected.

use super::{cert_columns, epoch_ms, finding, join_texts, last_seg, name_by_path, Client, Ctx, Data, Paging, R};
use crate::cell::Cell;
use crate::input::Target;
use crate::jsheet::{arr, at, boolean, first, int, join, text, Built};
use crate::log::Log;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

pub const TEMPLATE: &str = "fqdn,ip,username,password,port\n\
# collect with --source nsx; the NSX Manager cluster VIP (or one manager), an account with the Auditor role\n\
nsx-mgmt.example.local,10.0.0.40,audit,ChangeMe!\n\
nsx-wld01.example.local,,svc-veat@example.local,ChangeMe!\n";

const POLICY: &str = "/policy/api/v1";
const EP: &str = "/policy/api/v1/infra/sites/default/enforcement-points/default";

pub async fn login(t: &Target, http: &reqwest::Client, log: Arc<Log>) -> Result<Client> {
    let mut c = Client::new(http, t, log);
    let r = http
        .post(format!("{}/api/session/create", c.base))
        .header("Accept", "application/json")
        .form(&[("j_username", t.username.as_str()), ("j_password", t.password.as_str())])
        .send()
        .await
        .map_err(|e| anyhow!("cannot reach NSX Manager: {}", c.explain(&e)))?;
    let st = r.status().as_u16();
    let xsrf = r.headers().get("x-xsrf-token").and_then(|h| h.to_str().ok()).map(String::from);
    match st {
        200..=299 => {}
        401 | 403 => bail!("login failed for {}: wrong user name or password, or the account may not use the NSX API", t.username),
        404 => bail!("{}/api/session/create answered HTTP 404: this does not look like NSX Manager", c.base),
        _ => bail!("login failed for {}: HTTP {st}", t.username),
    }
    match xsrf {
        Some(x) => c.header("X-XSRF-TOKEN", x),
        // Older or proxied managers without a session token: fall back to basic auth.
        None => c.basic(&t.username, &t.password),
    }
    c.on_logout(reqwest::Method::POST, "/api/session/destroy");
    let ver = c.value("NSX version", "/api/v1/node/version").await.ok_or_else(|| anyhow!("{}/api/v1/node/version did not answer: this does not look like NSX Manager", c.base))?;
    c.version = first(&ver, &["product_version", "node_version"]);
    c.info = ver;
    Ok(c)
}

pub async fn check(c: &Client) -> String {
    let segs = super::count_of(c, "segments", "/policy/api/v1/infra/segments", Paging::Cursor).await;
    let tns = super::count_of(c, "host transport nodes", &format!("{EP}/host-transport-nodes"), Paging::Cursor).await;
    let t0 = super::count_of(c, "tier-0 gateways", "/policy/api/v1/infra/tier-0s", Paging::Cursor).await;
    format!("{segs}, {tns}, {t0}")
}

fn pol(path: &str) -> String {
    format!("{POLICY}{path}")
}

fn tag_parent(key: &'static str) -> impl Fn(&Value, &mut Value) {
    move |p, it| {
        it[key] = json!({"id": text(p.get("id")), "name": first(p, &["display_name", "id"]), "path": text(p.get("path"))});
    }
}

pub async fn fetch(c: &Client) -> Data {
    let mut d = Data::default();
    d.set_obj("version", c.info.clone());
    for (k, what, path) in [
        ("cluster", "manager cluster", "/api/v1/cluster"),
        ("cluster_status", "manager cluster status", "/api/v1/cluster/status"),
        ("vip", "cluster virtual IP", "/api/v1/cluster/api-virtual-ip"),
        ("node", "manager node settings", "/api/v1/node"),
        ("ntp", "NTP settings", "/api/v1/node/services/ntp"),
        ("dns", "DNS servers", "/api/v1/node/network/name-servers"),
        ("search", "DNS search domains", "/api/v1/node/network/search-domains"),
        ("mgmt_config", "management configuration", "/api/v1/configs/management"),
        ("backup", "backup configuration", "/api/v1/cluster/backups/config"),
        ("backup_history", "backup history", "/api/v1/cluster/backups/history"),
        ("vidm", "VMware Identity Manager settings", "/api/v1/node/aaa/providers/vidm"),
    ] {
        if let Some(v) = c.value(what, path).await {
            d.set_obj(k, v);
        }
    }
    let lists: &[(&str, &str, String, Paging)] = &[
        ("syslog", "syslog exporters", "/api/v1/node/services/syslog/exporters".into(), Paging::One("results")),
        ("compute_managers", "compute managers", "/api/v1/fabric/compute-managers".into(), Paging::Cursor),
        ("compute_collections", "compute collections", "/api/v1/fabric/compute-collections".into(), Paging::Cursor),
        ("discovered_nodes", "discovered nodes", "/api/v1/fabric/discovered-nodes".into(), Paging::Cursor),
        ("tzs", "transport zones", format!("{EP}/transport-zones"), Paging::Cursor),
        ("host_switch_profiles", "host switch profiles", pol("/infra/host-switch-profiles"), Paging::Cursor),
        ("tnps", "transport node profiles", pol("/infra/host-transport-node-profiles"), Paging::Cursor),
        ("tncs", "transport node collections", format!("{EP}/transport-node-collections"), Paging::Cursor),
        ("ip_pools", "IP pools", pol("/infra/ip-pools"), Paging::Cursor),
        ("host_tns", "host transport nodes", format!("{EP}/host-transport-nodes"), Paging::Cursor),
        ("tn_state", "transport node state", "/api/v1/transport-nodes/state".into(), Paging::Cursor),
        ("edge_tns", "edge transport nodes", "/api/v1/transport-nodes?node_types=EdgeNode".into(), Paging::Cursor),
        ("edge_clusters", "edge clusters", "/api/v1/edge-clusters".into(), Paging::Cursor),
        ("t0s", "tier-0 gateways", pol("/infra/tier-0s"), Paging::Cursor),
        ("t1s", "tier-1 gateways", pol("/infra/tier-1s"), Paging::Cursor),
        ("segments", "segments", pol("/infra/segments"), Paging::Cursor),
        ("gw_connections", "gateway connections", pol("/infra/gateway-connections"), Paging::Cursor),
        ("dvlan_connections", "distributed VLAN connections", pol("/infra/distributed-vlan-connections"), Paging::Cursor),
        ("ip_blocks", "IP blocks", pol("/infra/ip-blocks"), Paging::Cursor),
        ("projects", "projects", pol("/orgs/default/projects"), Paging::Cursor),
        ("dfw_policies", "distributed firewall policies", pol("/infra/domains/default/security-policies"), Paging::Cursor),
        ("gw_policies", "gateway firewall policies", pol("/infra/domains/default/gateway-policies"), Paging::Cursor),
        ("groups", "groups", pol("/infra/domains/default/groups"), Paging::Cursor),
        ("certificates", "certificates", "/api/v1/trust-management/certificates".into(), Paging::Cursor),
        ("licenses", "licenses", "/api/v1/licenses".into(), Paging::One("results")),
        ("role_bindings", "role bindings", "/api/v1/aaa/role-bindings".into(), Paging::Cursor),
        ("ldap", "LDAP identity sources", pol("/aaa/ldap-identity-sources"), Paging::One("results")),
        ("alarms", "open alarms", "/api/v1/alarms?status=OPEN".into(), Paging::Cursor),
    ];
    for (k, what, path, paging) in lists {
        if let Some(v) = c.list(what, path, *paging).await {
            d.set_list(k, v);
        }
    }
    // compute manager status
    let mut cms = d.list("compute_managers").to_vec();
    c.each_value("compute manager status", &mut cms, |p| Some(format!("/api/v1/fabric/compute-managers/{}/status", text(p.get("id")))), "_status").await;
    d.set_list("compute_managers", cms);
    // IP pool subnets
    let subnets = c.each("IP pool subnets", d.list("ip_pools"), Paging::Cursor, |p| Some(format!("{}/ip-subnets", pol(&text(p.get("path"))))), tag_parent("_pool")).await;
    d.set_list("ip_subnets", subnets);
    // tier-0: locale services, interfaces, BGP, neighbours, static routes
    let t0_ls = c.each("tier-0 locale services", d.list("t0s"), Paging::Cursor, |p| Some(format!("{}/locale-services", pol(&text(p.get("path"))))), tag_parent("_gw")).await;
    let ifs = c.each("tier-0 interfaces", &t0_ls, Paging::Cursor, |p| Some(format!("{}/interfaces", pol(&text(p.get("path"))))), |p, it| it["_gw"] = p["_gw"].clone()).await;
    let mut t0_ls = t0_ls;
    c.each_value("tier-0 BGP", &mut t0_ls, |p| Some(format!("{}/bgp", pol(&text(p.get("path"))))), "_bgp").await;
    let nbrs = c.each("BGP neighbours", &t0_ls, Paging::Cursor, |p| Some(format!("{}/bgp/neighbors", pol(&text(p.get("path"))))), |p, it| it["_gw"] = p["_gw"].clone()).await;
    d.set_list("t0_ls", t0_ls);
    d.set_list("t0_ifs", ifs);
    d.set_list("bgp_neighbors", nbrs);
    let routes = c.each("tier-0 static routes", d.list("t0s"), Paging::Cursor, |p| Some(format!("{}/static-routes", pol(&text(p.get("path"))))), tag_parent("_gw")).await;
    d.set_list("static_routes", routes);
    let t1_ls = c.each("tier-1 locale services", d.list("t1s"), Paging::Cursor, |p| Some(format!("{}/locale-services", pol(&text(p.get("path"))))), tag_parent("_gw")).await;
    d.set_list("t1_ls", t1_ls);
    // NAT on tier-0 and tier-1 gateways
    let gws: Vec<Value> = d.list("t0s").iter().map(|g| with_tier(g, "Tier-0")).chain(d.list("t1s").iter().map(|g| with_tier(g, "Tier-1"))).collect();
    let nat = c.each("NAT rules", &gws, Paging::Cursor, |p| Some(format!("{}/nat/USER/nat-rules", pol(&text(p.get("path"))))), |p, it| {
        it["_gw"] = json!({"name": first(p, &["display_name", "id"]), "tier": text(p.get("_tier"))});
    })
    .await;
    d.set_list("nat_rules", nat);
    // VPC model, per project
    let projects = d.list("projects").to_vec();
    let vpcs = c.each("VPCs", &projects, Paging::Cursor, |p| Some(format!("{}/vpcs", pol(&text(p.get("path"))))), tag_parent("_project")).await;
    let vpc_subnets = c.each("VPC subnets", &vpcs, Paging::Cursor, |p| Some(format!("{}/subnets", pol(&text(p.get("path"))))), |p, it| {
        it["_project"] = p["_project"].clone();
        it["_vpc"] = json!(first(p, &["display_name", "id"]));
    })
    .await;
    let vpc_att = c.each("VPC attachments", &vpcs, Paging::Cursor, |p| Some(format!("{}/attachments", pol(&text(p.get("path"))))), |p, it| it["_vpc_path"] = json!(text(p.get("path")))).await;
    let tgws = c.each("transit gateways", &projects, Paging::Cursor, |p| Some(format!("{}/transit-gateways", pol(&text(p.get("path"))))), tag_parent("_project")).await;
    let tgw_att = c.each("transit gateway attachments", &tgws, Paging::Cursor, |p| Some(format!("{}/attachments", pol(&text(p.get("path"))))), |p, it| it["_tgw_path"] = json!(text(p.get("path")))).await;
    let profiles = c.each("VPC connectivity profiles", &projects, Paging::Cursor, |p| Some(format!("{}/vpc-connectivity-profiles", pol(&text(p.get("path"))))), tag_parent("_project")).await;
    let pblocks = c.each("project IP blocks", &projects, Paging::Cursor, |p| Some(format!("{}/infra/ip-blocks", pol(&text(p.get("path"))))), tag_parent("_project")).await;
    d.set_list("vpcs", vpcs);
    d.set_list("vpc_subnets", vpc_subnets);
    d.set_list("vpc_attachments", vpc_att);
    d.set_list("tgws", tgws);
    d.set_list("tgw_attachments", tgw_att);
    d.set_list("vpc_profiles", profiles);
    // project blocks that are not the default project's view of the infra blocks
    let infra_paths: Vec<String> = d.list("ip_blocks").iter().map(|b| text(b.get("path"))).collect();
    d.add_list("ip_blocks", pblocks.into_iter().filter(|b| !infra_paths.contains(&text(b.get("path")))).collect());
    // firewall rules
    let dfw = c.each("distributed firewall rules", d.list("dfw_policies"), Paging::Cursor, |p| Some(format!("{}/rules", pol(&text(p.get("path"))))), |p, it| {
        it["_policy"] = json!({"name": first(p, &["display_name", "id"]), "category": text(p.get("category"))});
    })
    .await;
    d.set_list("dfw_rules", dfw);
    let gfw = c.each("gateway firewall rules", d.list("gw_policies"), Paging::Cursor, |p| Some(format!("{}/rules", pol(&text(p.get("path"))))), |p, it| {
        it["_policy"] = json!({"name": first(p, &["display_name", "id"]), "category": text(p.get("category"))});
    })
    .await;
    d.set_list("gw_rules", gfw);
    d
}

fn with_tier(g: &Value, tier: &str) -> Value {
    let mut g = g.clone();
    g["_tier"] = json!(tier);
    g
}

pub fn counts(d: &Data) -> Vec<(&'static str, usize)> {
    vec![
        ("manager nodes", manager_nodes(d).len()),
        ("host transport nodes", d.list("host_tns").len()),
        ("edge nodes", d.list("edge_tns").len()),
        ("tier-0 gateways", d.list("t0s").len()),
        ("tier-1 gateways", d.list("t1s").len()),
        ("segments", d.list("segments").len()),
        ("projects", d.list("projects").len()),
        ("VPCs", d.list("vpcs").len()),
        ("firewall rules", d.list("dfw_rules").len() + d.list("gw_rules").len()),
        ("open alarms", d.list("alarms").len()),
    ]
}

// ---------------------------------------------------------------- helpers

fn manager_nodes(d: &Data) -> Vec<Value> {
    arr(d.obj("cluster"), "nodes").into_iter().cloned().collect()
}

/// "10.0.0.2/24, 10.0.1.2/24" from NSX subnets ([{ip_addresses, prefix_len}]).
fn subnets(v: &Value, path: &str) -> String {
    join(v, path, |s| {
        let ips = text(s.get("ip_addresses"));
        let len = text(s.get("prefix_len"));
        if ips.is_empty() { String::new() } else if len.is_empty() { ips } else { ips.split(", ").map(|i| format!("{i}/{len}")).collect::<Vec<_>>().join(", ") }
    })
}

fn names_of(items: &[Value], paths: &[&Value]) -> String {
    join_texts(paths.iter().map(|p| name_by_path(items, &text(Some(p)))))
}

fn tz_names(d: &Data, v: &Value, path: &str, key: &str) -> String {
    join(v, path, |e| {
        let id = text(e.get(key));
        d.list("tzs").iter().find(|t| text(t.get("path")) == id || text(t.get("id")) == id || text(t.get("unique_id")) == id).map(|t| first(t, &["display_name", "id"])).unwrap_or_else(|| last_seg(&id))
    })
}

fn profile_names(d: &Data, v: &Value, path: &str) -> String {
    join(v, path, |p| {
        let id = text(p.get("value"));
        let kind = text(p.get("key")).replace("HostSwitchProfile", "");
        let name = name_by_path(d.list("host_switch_profiles"), &id);
        if kind.is_empty() { name } else { format!("{kind}: {name}") }
    })
}

fn ip_assignment(d: &Data, v: &Value) -> String {
    let t = text(at(v, "ip_assignment_spec.resource_type"));
    let pool = text(at(v, "ip_assignment_spec.ip_pool_id"));
    match t.as_str() {
        "StaticIpPoolSpec" => format!("IP pool {}", name_by_path(d.list("ip_pools"), &pool)),
        "AssignedByDhcp" => "DHCP".into(),
        "StaticIpListSpec" => format!("static {}", text(at(v, "ip_assignment_spec.ip_list"))),
        "NoIpv4" => "none".into(),
        x => x.to_string(),
    }
}

fn edge_cluster_name(d: &Data, path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    let id = last_seg(path);
    d.list("edge_clusters").iter().find(|e| text(e.get("id")) == id).map(|e| first(e, &["display_name", "id"])).unwrap_or(id)
}

fn edge_node_name(d: &Data, path_or_id: &str) -> String {
    let id = last_seg(path_or_id);
    d.list("edge_tns").iter().find(|e| text(e.get("id")) == id || text(e.get("node_id")) == id).map(|e| first(e, &["display_name", "id"])).unwrap_or(id)
}

fn tn_state<'d>(d: &'d Data, id: &str) -> Option<&'d Value> {
    d.list("tn_state").iter().find(|s| text(s.get("transport_node_id")) == id)
}

fn teps(state: Option<&Value>) -> String {
    let Some(s) = state else { return String::new() };
    let mut out = Vec::new();
    for hs in arr(s, "host_switch_states") {
        for e in arr(hs, "endpoints") {
            let ip = text(e.get("ip"));
            if !ip.is_empty() {
                out.push(ip);
            }
        }
    }
    out.join(", ")
}

fn cluster_of_host(d: &Data, h: &Value) -> String {
    let did = text(at(h, "node_deployment_info.discovered_node_id"));
    let parent = d.list("discovered_nodes").iter().find(|n| !did.is_empty() && (text(n.get("external_id")) == did || text(n.get("id")) == did)).map(|n| text(n.get("parent_compute_collection"))).unwrap_or_default();
    collection_name(d, &parent)
}

fn collection_name(d: &Data, id: &str) -> String {
    if id.is_empty() {
        return String::new();
    }
    d.list("compute_collections").iter().find(|c| text(c.get("external_id")) == id || text(c.get("id")) == id).map(|c| first(c, &["display_name", "id"])).unwrap_or_else(|| id.to_string())
}

fn schedule_text(s: &Value) -> String {
    match text(s.get("resource_type")).as_str() {
        "IntervalBackupSchedule" => int(s.get("seconds_between_backups")).map(|x| format!("every {} min", x / 60)).unwrap_or_default(),
        "WeeklyBackupSchedule" => format!("weekly {} at {:02}:{:02}", text(s.get("days_of_week")), int(s.get("hour_of_day")).unwrap_or(0), int(s.get("minute_of_day")).unwrap_or(0)),
        x => x.to_string(),
    }
}

fn last_backup(d: &Data) -> (Option<i64>, Option<bool>, String) {
    let h = d.obj("backup_history");
    let mut best: (Option<i64>, Option<bool>, String) = (None, None, String::new());
    for k in ["cluster_backup_statuses", "node_backup_statuses", "inventory_backup_statuses"] {
        for s in arr(h, k) {
            let t = epoch_ms(s.get("end_time")).or_else(|| epoch_ms(s.get("start_time")));
            if t > best.0 {
                best = (t, boolean(s.get("success")), text(s.get("error_message")));
            }
        }
    }
    best
}

fn severity(s: &str) -> &'static str {
    match s.to_ascii_uppercase().as_str() {
        "CRITICAL" | "HIGH" => "Critical",
        "MEDIUM" => "Warning",
        _ => "Info",
    }
}

// ---------------------------------------------------------------- sheets

pub fn sheets(d: &Data, ctx: &Ctx) -> Vec<Built> {
    let mut out = Vec::new();
    let (lb_time, lb_ok, lb_err) = last_backup(d);
    let b = d.obj("backup");
    let st = d.obj("cluster_status");
    let site = json!({
        "version": text(at(d.obj("version"), "product_version")), "node": text(at(d.obj("version"), "node_version")),
        "cluster": text(at(d.obj("cluster"), "cluster_id")), "nodes": manager_nodes(d).len(),
        "status": first(st, &["detailed_cluster_status.overall_status", "mgmt_cluster_status.status"]),
        "mgmt": text(at(st, "mgmt_cluster_status.status")), "control": text(at(st, "control_cluster_status.status")),
        "vip": first(d.obj("vip"), &["ip_address", "ip6_address"]), "vipFqdn": text(at(d.obj("vip"), "force_fqdn")),
        "publish": at(d.obj("mgmt_config"), "publish_fqdns"),
        "tz": text(at(d.obj("node"), "timezone")),
        "ntp": first(d.obj("ntp"), &["service_properties.servers"]), "ntpOn": text(at(d.obj("ntp"), "service_properties.start_on_boot")),
        "dns": text(at(d.obj("dns"), "name_servers")), "search": text(at(d.obj("search"), "search_domains")),
        "syslog": join_texts(d.list("syslog").iter().map(|e| format!("{}:{} {} {}", text(e.get("server")), text(e.get("port")), text(e.get("protocol")), text(e.get("level"))).trim().to_string())),
        "backup": at(b, "backup_enabled"), "schedule": schedule_text(at(b, "backup_schedule").unwrap_or(&Value::Null)),
        "target": format!("{} {}", text(at(b, "remote_file_server.server")), text(at(b, "remote_file_server.directory_path"))).trim().to_string(),
        "protocol": text(at(b, "remote_file_server.protocol.protocol_name")),
        "lastOk": lb_ok, "lastErr": lb_err,
        "vidm": at(d.obj("vidm"), "vidm_enable"), "vidmHost": text(at(d.obj("vidm"), "host_name")),
        "ldap": d.list("ldap").len(), "cms": d.list("compute_managers").len(),
    });
    out.push(ctx.sheet_ordered("nsxManager", &[site], |r, v| {
        r.s("NSX version", v, "version");
        r.s("Node version", v, "node");
        r.s("Cluster ID", v, "cluster");
        r.i("Manager nodes", v, "nodes");
        r.s("Cluster status", v, "status");
        r.s("Management cluster status", v, "mgmt");
        r.s("Control cluster status", v, "control");
        r.s("Cluster VIP", v, "vip");
        r.s("VIP FQDN", v, "vipFqdn");
        r.b("Publish FQDNs", v, "publish");
        r.s("Time zone", v, "tz");
        r.s("NTP servers", v, "ntp");
        r.s("DNS servers", v, "dns");
        r.s("DNS search domains", v, "search");
        r.s("Syslog exporters", v, "syslog");
        r.b("Backup enabled", v, "backup");
        r.s("Backup schedule", v, "schedule");
        r.s("Backup target", v, "target");
        r.s("Backup protocol", v, "protocol");
        r.put("Last backup", true, Cell::date(if v.is_null() { None } else { lb_time.and_then(crate::util::from_millis) }));
        r.b("Last backup succeeded", v, "lastOk");
        r.s("Last backup error", v, "lastErr");
        r.b("VMware Identity Manager", v, "vidm");
        r.s("Identity Manager host", v, "vidmHost");
        r.i("LDAP identity sources", v, "ldap");
        r.i("Compute managers", v, "cms");
    }));

    let nodes = manager_nodes(d);
    out.push(ctx.sheet("nsxManagerNode", &nodes, |r, v| {
        r.t("Node", first(v, &["fqdn", "node_uuid"]));
        r.t("IP address", join(v, "entities", |e| if text(e.get("entity_type")) == "MANAGER" { text(e.get("ip_address")) } else { String::new() }));
        r.s("Node ID", v, "node_uuid");
        r.t("Roles", join(v, "entities", |e| text(e.get("entity_type"))));
        r.s("Status", v, "status");
    }));

    out.push(ctx.sheet("nsxComputeManager", d.list("compute_managers"), |r, v| {
        r.s("Name", v, "display_name");
        r.s("Server", v, "server");
        r.s("Type", v, "origin_type");
        r.s("Version", v, "_status.version");
        r.s("Connection", v, "_status.connection_status");
        r.s("Registration", v, "_status.registration_status");
        r.b("Trust (OIDC provider)", v, "set_as_oidc_provider");
        r.b("Service account", v, "create_service_account");
        r.s("Access level", v, "access_level_for_oidc");
        r.b("Multi NSX", v, "multi_nsx");
        r.s("Thumbprint", v, "credential.thumbprint");
    }));

    out.push(ctx.sheet("nsxTransportZone", d.list("tzs"), |r, v| {
        r.s("Name", v, "display_name");
        r.s("Type", v, "tz_type");
        r.b("Default", v, "is_default");
        r.s("Uplink teaming policies", v, "uplink_teaming_policy_names");
        r.b("Nested NSX", v, "nested_nsx");
        r.s("Description", v, "description");
        r.s("ID", v, "id");
    }));

    let uplink: Vec<Value> = d.list("host_switch_profiles").iter().filter(|p| text(p.get("resource_type")).contains("Uplink")).cloned().collect();
    out.push(ctx.sheet("nsxUplinkProfile", &uplink, |r, v| {
        r.s("Name", v, "display_name");
        r.s("Teaming policy", v, "teaming.policy");
        r.t("Active uplinks", join(v, "teaming.active_list", |u| text(u.get("uplink_name"))));
        r.t("Standby uplinks", join(v, "teaming.standby_list", |u| text(u.get("uplink_name"))));
        r.t("Named teamings", join(v, "named_teamings", |n| format!("{} ({}: {}{})", text(n.get("name")), text(n.get("policy")), join(n, "active_list", |u| text(u.get("uplink_name"))), {
            let s = join(n, "standby_list", |u| text(u.get("uplink_name")));
            if s.is_empty() { String::new() } else { format!(" / {s}") }
        })));
        r.i("Transport VLAN", v, "transport_vlan");
        r.i("MTU", v, "mtu");
        r.t("LAGs", join(v, "lags", |l| format!("{} ({} uplinks, {} {})", text(l.get("name")), text(l.get("number_of_uplinks")), text(l.get("mode")), text(l.get("load_balance_algorithm")))));
    }));
    let other: Vec<Value> = d.list("host_switch_profiles").iter().filter(|p| !text(p.get("resource_type")).contains("Uplink")).cloned().collect();
    out.push(ctx.sheet("nsxSwitchProfile", &other, |r, v| {
        r.s("Name", v, "display_name");
        r.t("Type", text(v.get("resource_type")).replace("HostSwitchProfile", "").replace("Policy", ""));
        r.t("Settings", {
            let mut s = Vec::new();
            for (k, l) in [("send_enabled", "LLDP send"), ("enabled", "enabled"), ("active_health_check_enabled", "health check"), ("mtu", "MTU")] {
                let t = text(v.get(k));
                if !t.is_empty() {
                    s.push(format!("{l} {t}"));
                }
            }
            s.join(", ")
        });
    }));

    let mut tnp_rows = Vec::new();
    for p in d.list("tnps") {
        for hs in arr(p, "host_switch_spec.host_switches") {
            let mut x = hs.clone();
            x["_tnp"] = json!(first(p, &["display_name", "id"]));
            x["_path"] = json!(text(p.get("path")));
            tnp_rows.push(x);
        }
        if arr(p, "host_switch_spec.host_switches").is_empty() {
            tnp_rows.push(json!({"_tnp": first(p, &["display_name", "id"]), "_path": text(p.get("path"))}));
        }
    }
    out.push(ctx.sheet("nsxTransportNodeProfile", &tnp_rows, |r, v| {
        r.s("Profile", v, "_tnp");
        r.s("Host switch", v, "host_switch_name");
        r.s("Switch type", v, "host_switch_type");
        r.s("Mode", v, "host_switch_mode");
        r.s("VDS ID", v, "host_switch_id");
        r.t("Transport zones", tz_names(d, v, "transport_zone_endpoints", "transport_zone_id"));
        r.t("Profiles", profile_names(d, v, "host_switch_profile_ids"));
        r.t("Uplink mapping", join(v, "uplinks", |u| format!("{} -> {}", text(u.get("uplink_name")), first(u, &["vds_uplink_name", "vds_lag_name"]))));
        r.t("TEP addressing", ip_assignment(d, v));
        r.t("Applied to clusters", join_texts(d.list("tncs").iter().filter(|c| text(c.get("transport_node_profile_id")) == text(v.get("_path"))).map(|c| collection_name(d, &text(c.get("compute_collection_id"))))));
    }));

    out.push(ctx.sheet("nsxIpPool", d.list("ip_subnets"), |r, v| {
        r.s("Pool", v, "_pool.name");
        r.s("Subnet", v, "display_name");
        r.s("CIDR", v, "cidr");
        r.s("Gateway", v, "gateway_ip");
        r.t("Ranges", join(v, "allocation_ranges", |a| format!("{}-{}", text(a.get("start")), text(a.get("end")))));
        r.s("DNS servers", v, "dns_nameservers");
        r.s("DNS suffix", v, "dns_suffix");
        r.t("Type", text(v.get("resource_type")).replace("IpAddressPool", "").replace("Subnet", ""));
    }));

    let hosts: Vec<Value> = d.list("host_tns").to_vec();
    out.push(ctx.sheet("nsxHostNode", &hosts, |r, v| {
        let name = first(v, &["node_deployment_info.fqdn", "display_name"]);
        let state = if v.is_null() { None } else { tn_state(d, &text(v.get("id"))) };
        r.t("Host", ctx_host(r, &name));
        r.t("Cluster", if v.is_null() { String::new() } else { cluster_of_host(d, v) });
        let ips = text(at(v, "node_deployment_info.ip_addresses"));
        r.t("Management IP", r.ctx.ip(&ips));
        r.s("OS", v, "node_deployment_info.os_type");
        r.s("OS version", v, "node_deployment_info.os_version");
        r.t("Host switches", join(v, "host_switch_spec.host_switches", |h| format!("{} ({})", text(h.get("host_switch_name")), text(h.get("host_switch_mode")))));
        r.t("Transport zones", join_texts(arr(v, "host_switch_spec.host_switches").into_iter().map(|h| tz_names(d, h, "transport_zone_endpoints", "transport_zone_id"))));
        r.t("TEP IPs", r.ctx.ip(&teps(state)));
        r.t("State", state.map(|s| text(s.get("state"))).unwrap_or_default());
        r.t("Deployment state", state.map(|s| text(at(s, "node_deployment_state.state"))).unwrap_or_default());
    }));

    out.push(ctx.sheet("nsxEdgeNode", d.list("edge_tns"), |r, v| {
        let state = if v.is_null() { None } else { tn_state(d, &text(v.get("id"))) };
        let cfg = "node_deployment_info.deployment_config";
        r.t("Edge node", first(v, &["display_name", "node_deployment_info.node_settings.hostname"]));
        r.s("Host name", v, "node_deployment_info.node_settings.hostname");
        r.t("Edge cluster", if v.is_null() { String::new() } else { join_texts(d.list("edge_clusters").iter().filter(|e| arr(e, "members").iter().any(|m| text(m.get("transport_node_id")) == text(v.get("id")))).map(|e| first(e, &["display_name", "id"]))) });
        r.s("Form factor", v, &format!("{cfg}.form_factor"));
        r.t("Management IP", join(v, &format!("{cfg}.vm_deployment_config.management_port_subnets"), |s| format!("{}/{}", text(s.get("ip_addresses")), text(s.get("prefix_length")))));
        r.s("Default gateway", v, &format!("{cfg}.vm_deployment_config.default_gateway_addresses"));
        let vc = text(at(v, &format!("{cfg}.vm_deployment_config.vc_id")));
        r.t("vCenter", d.list("compute_managers").iter().find(|c| text(c.get("id")) == vc).map(|c| first(c, &["display_name", "server"])).unwrap_or(vc));
        let comp = text(at(v, &format!("{cfg}.vm_deployment_config.compute_id")));
        r.t("Compute (cluster)", d.list("compute_collections").iter().find(|c| !comp.is_empty() && text(c.get("external_id")).split(':').next() == Some(comp.as_str())).map(|c| first(c, &["display_name"])).unwrap_or(comp));
        r.s("Datastore", v, &format!("{cfg}.vm_deployment_config.storage_id"));
        r.s("Management network", v, &format!("{cfg}.vm_deployment_config.management_network_id"));
        r.s("Data networks", v, &format!("{cfg}.vm_deployment_config.data_network_ids"));
        r.t("Host switches", join(v, "host_switch_spec.host_switches", |h| format!("{} [{}]", text(h.get("host_switch_name")), join(h, "pnics", |p| format!("{}={}", text(p.get("device_name")), text(p.get("uplink_name")))))));
        r.t("Transport zones", join_texts(arr(v, "host_switch_spec.host_switches").into_iter().map(|h| tz_names(d, h, "transport_zone_endpoints", "transport_zone_id"))));
        r.t("Uplink profiles", join_texts(arr(v, "host_switch_spec.host_switches").into_iter().map(|h| profile_names(d, h, "host_switch_profile_ids"))));
        r.t("TEP IPs", teps(state));
        r.s("DNS servers", v, "node_deployment_info.node_settings.dns_servers");
        r.s("NTP servers", v, "node_deployment_info.node_settings.ntp_servers");
        r.s("Search domains", v, "node_deployment_info.node_settings.search_domains");
        r.b("SSH enabled", v, "node_deployment_info.node_settings.enable_ssh");
        r.t("State", state.map(|s| text(s.get("state"))).unwrap_or_default());
        r.t("Deployment state", state.map(|s| text(at(s, "node_deployment_state.state"))).unwrap_or_default());
    }));

    out.push(ctx.sheet("nsxEdgeCluster", d.list("edge_clusters"), |r, v| {
        r.s("Name", v, "display_name");
        r.n("Members", if v.is_null() { None } else { Some(arr(v, "members").len() as i64) });
        r.t("Edge nodes", join(v, "members", |m| edge_node_name(d, &text(m.get("transport_node_id")))));
        r.s("Deployment type", v, "deployment_type");
        r.s("Member type", v, "member_node_type");
        r.t("Profiles", join(v, "cluster_profile_bindings", |p| text(p.get("profile_id"))));
        r.s("ID", v, "id");
    }));

    // routing
    let ls_of = |gw_id: &str, list: &str| -> Vec<Value> { d.list(list).iter().filter(|l| text(at(l, "_gw.id")) == gw_id).cloned().collect() };
    out.push(ctx.sheet("nsxTier0", d.list("t0s"), |r, v| {
        let ls = if v.is_null() { Vec::new() } else { ls_of(&text(v.get("id")), "t0_ls") };
        let bgp = ls.iter().find_map(|l| l.get("_bgp").cloned()).unwrap_or(Value::Null);
        r.s("Name", v, "display_name");
        r.t("Type", if at(v, "vrf_config").is_some() { "VRF".to_string() } else { "Tier-0".to_string() });
        r.t("Parent tier-0 (VRF)", name_by_path(d.list("t0s"), &text(at(v, "vrf_config.tier0_path"))));
        r.s("HA mode", v, "ha_mode");
        r.s("Failover mode", v, "failover_mode");
        r.t("Edge cluster", join_texts(ls.iter().map(|l| edge_cluster_name(d, &text(l.get("edge_cluster_path"))))));
        r.t("Preferred edges", join_texts(ls.iter().map(|l| join(l, "preferred_edge_paths", |p| edge_node_name(d, &text(Some(p)))))));
        r.bv("BGP enabled", boolean(bgp.get("enabled")));
        r.t("Local AS", text(bgp.get("local_as_num")));
        r.bv("ECMP", boolean(bgp.get("ecmp")));
        r.bv("Inter-SR iBGP", boolean(bgp.get("inter_sr_ibgp")));
        r.t("Graceful restart", text(at(&bgp, "graceful_restart_config.mode")));
        r.s("Transit subnets", v, "transit_subnets");
        r.s("Internal transit subnets", v, "internal_transit_subnets");
        r.t("Route redistribution", join_texts(ls.iter().map(|l| join(l, "route_redistribution_config.redistribution_rules", |x| format!("{}: {}", text(x.get("name")), text(x.get("route_redistribution_types")))))));
        r.s("Route distinguisher", v, "vrf_config.route_distinguisher");
        r.s("ID", v, "id");
    }));

    out.push(ctx.sheet("nsxTier0Interface", d.list("t0_ifs"), |r, v| {
        r.s("Gateway", v, "_gw.name");
        r.s("Interface", v, "display_name");
        r.s("Type", v, "type");
        r.t("Addresses", subnets(v, "subnets"));
        r.t("Edge node", edge_node_name(d, &text(v.get("edge_path"))));
        r.t("Segment", name_by_path(d.list("segments"), &text(v.get("segment_path"))));
        r.i("Access VLAN", v, "access_vlan_id");
        r.i("MTU", v, "mtu");
        r.s("uRPF", v, "urpf_mode");
    }));

    out.push(ctx.sheet("nsxBgpNeighbor", d.list("bgp_neighbors"), |r, v| {
        r.s("Gateway", v, "_gw.name");
        r.s("Neighbor", v, "neighbor_address");
        r.s("Remote AS", v, "remote_as_num");
        r.s("Source addresses", v, "source_addresses");
        r.b("BFD", v, "bfd.enabled");
        r.i("BFD interval (ms)", v, "bfd.interval");
        r.i("BFD multiplier", v, "bfd.multiple");
        r.i("Keep alive (s)", v, "keep_alive_time");
        r.i("Hold down (s)", v, "hold_down_time");
        r.i("Max hop limit", v, "maximum_hop_limit");
        r.b("Allow AS in", v, "allow_as_in");
        r.s("Graceful restart", v, "graceful_restart_mode");
        r.t("Route filters", join(v, "route_filtering", |f| format!("{} in:{} out:{}", text(f.get("address_family")), text(f.get("in_route_filters")).split('/').next_back().unwrap_or(""), text(f.get("out_route_filters")).split('/').next_back().unwrap_or(""))));
        r.s("Description", v, "description");
    }));

    out.push(ctx.sheet("nsxStaticRoute", d.list("static_routes"), |r, v| {
        r.s("Gateway", v, "_gw.name");
        r.s("Network", v, "network");
        r.t("Next hops", join(v, "next_hops", |h| format!("{} (AD {})", text(h.get("ip_address")), text(h.get("admin_distance")))));
        r.s("Name", v, "display_name");
    }));

    out.push(ctx.sheet("nsxTier1", d.list("t1s"), |r, v| {
        let ls = if v.is_null() { Vec::new() } else { ls_of(&text(v.get("id")), "t1_ls") };
        r.s("Name", v, "display_name");
        r.t("Tier-0", name_by_path(d.list("t0s"), &text(v.get("tier0_path"))));
        r.t("Edge cluster", join_texts(ls.iter().map(|l| edge_cluster_name(d, &text(l.get("edge_cluster_path"))))));
        r.s("HA mode", v, "ha_mode");
        r.s("Failover mode", v, "failover_mode");
        r.s("Route advertisement", v, "route_advertisement_types");
        r.s("Pool allocation", v, "pool_allocation");
        r.b("Standby relocation", v, "enable_standby_relocation");
        r.s("Type", v, "type");
        r.s("ID", v, "id");
    }));

    out.push(ctx.sheet("nsxSegment", d.list("segments"), |r, v| {
        r.s("Name", v, "display_name");
        r.s("Type", v, "type");
        r.t("Transport zone", name_by_path(d.list("tzs"), &text(v.get("transport_zone_path"))));
        r.t("Connected to", {
            let p = text(v.get("connectivity_path"));
            if p.is_empty() { String::new() } else { name_by_path(&[d.list("t0s"), d.list("t1s")].concat(), &p) }
        });
        r.s("VLAN IDs", v, "vlan_ids");
        r.t("Gateway / subnets", join(v, "subnets", |s| first(s, &["gateway_address", "network"])));
        r.t("DHCP ranges", join(v, "subnets", |s| text(s.get("dhcp_ranges"))));
        r.s("Replication mode", v, "replication_mode");
        r.s("Teaming policy", v, "advanced_config.uplink_teaming_policy_name");
        r.s("Admin state", v, "admin_state");
        r.i("Overlay ID (VNI)", v, "overlay_id");
        r.s("ID", v, "id");
    }));

    // VPC model
    let conns: Vec<Value> = d.list("gw_connections").iter().map(|c| { let mut c = c.clone(); c["_kind"] = json!("Centralized (tier-0)"); c }).chain(d.list("dvlan_connections").iter().map(|c| { let mut c = c.clone(); c["_kind"] = json!("Distributed VLAN"); c })).collect();
    out.push(ctx.sheet("nsxGatewayConnection", &conns, |r, v| {
        r.s("Name", v, "display_name");
        r.s("Kind", v, "_kind");
        r.t("Tier-0", name_by_path(d.list("t0s"), &text(v.get("tier0_path"))));
        r.s("VLAN", v, "vlan_id");
        r.s("Gateway addresses", v, "gateway_addresses");
        r.s("Aggregate routes", v, "aggregate_routes");
        r.b("Advertise outbound filters", v, "advertise_outbound_route_filters");
        r.s("ID", v, "id");
    }));

    out.push(ctx.sheet("nsxIpBlock", d.list("ip_blocks"), |r, v| {
        r.s("Name", v, "display_name");
        r.t("Project", text(at(v, "_project.name")));
        r.t("CIDRs", first(v, &["cidrs", "cidr"]));
        r.s("Visibility", v, "visibility");
        r.t("Ranges", join(v, "ranges", |x| format!("{}-{}", text(x.get("start")), text(x.get("end")))));
        r.s("Excluded", v, "excluded_ips");
        r.b("Subnet exclusive", v, "is_subnet_exclusive");
        r.s("ID", v, "id");
    }));

    out.push(ctx.sheet("nsxProject", d.list("projects"), |r, v| {
        r.s("Name", v, "display_name");
        r.s("Short ID", v, "short_id");
        r.t("Tier-0s", names_of(d.list("t0s"), &arr(v, "tier_0s")));
        r.t("Edge clusters", join(v, "site_infos", |s| join(s, "edge_cluster_paths", |p| edge_cluster_name(d, &text(Some(p))))));
        r.t("External IP blocks", names_of(d.list("ip_blocks"), &arr(v, "external_ipv4_blocks")));
        r.t("External connections", join_texts(arr(v, "tgw_external_connections").into_iter().map(|p| name_by_path(&conns, &text(Some(p))))));
        r.b("Default DFW rules", v, "activate_default_dfw_rules");
        r.n("VPCs", if v.is_null() { None } else { Some(d.list("vpcs").iter().filter(|x| text(at(x, "_project.id")) == text(v.get("id"))).count() as i64) });
        r.s("ID", v, "id");
    }));

    out.push(ctx.sheet("nsxTransitGateway", d.list("tgws"), |r, v| {
        r.s("Project", v, "_project.name");
        r.s("Name", v, "display_name");
        r.b("Default", v, "is_default");
        r.s("Transit subnets", v, "transit_subnets");
        r.t("Attachments", join_texts(d.list("tgw_attachments").iter().filter(|a| !v.is_null() && text(a.get("_tgw_path")) == text(v.get("path"))).map(|a| {
            let p = text(a.get("connection_path"));
            format!("{} -> {}", first(a, &["display_name", "id"]), name_by_path(&conns, &p))
        })));
        r.s("High availability", v, "high_availability_config.ha_mode");
        r.s("ID", v, "id");
    }));

    out.push(ctx.sheet("nsxVpcProfile", d.list("vpc_profiles"), |r, v| {
        r.s("Project", v, "_project.name");
        r.s("Name", v, "display_name");
        r.t("Transit gateway", name_by_path(d.list("tgws"), &text(v.get("transit_gateway_path"))));
        r.t("External IP blocks", names_of(d.list("ip_blocks"), &arr(v, "external_ip_blocks")));
        r.t("Private TGW IP blocks", names_of(d.list("ip_blocks"), &arr(v, "private_tgw_ip_blocks")));
        r.b("Service gateway", v, "service_gateway.enable");
        r.b("Default outbound NAT", v, "service_gateway.nat_config.enable_default_snat");
        r.s("Edge cluster", v, "service_gateway.edge_cluster_paths");
        r.b("Default", v, "is_default");
    }));

    out.push(ctx.sheet("nsxVpc", d.list("vpcs"), |r, v| {
        r.s("Project", v, "_project.name");
        r.s("Name", v, "display_name");
        r.s("Short ID", v, "short_id");
        r.s("Private IPs", v, "private_ips");
        r.t("Connectivity profile", join_texts(d.list("vpc_attachments").iter().filter(|a| !v.is_null() && text(a.get("_vpc_path")) == text(v.get("path"))).map(|a| name_by_path(d.list("vpc_profiles"), &text(a.get("vpc_connectivity_profile"))))));
        r.b("Load balancer", v, "load_balancer_vpc_endpoint.enabled");
        r.s("IP address type", v, "ip_address_type");
        r.n("Subnets", if v.is_null() { None } else { Some(d.list("vpc_subnets").iter().filter(|s| text(s.get("_vpc")) == first(v, &["display_name", "id"]) && text(at(s, "_project.id")) == text(at(v, "_project.id"))).count() as i64) });
        r.s("ID", v, "id");
    }));

    out.push(ctx.sheet("nsxVpcSubnet", d.list("vpc_subnets"), |r, v| {
        r.s("Project", v, "_project.name");
        r.s("VPC", v, "_vpc");
        r.s("Subnet", v, "display_name");
        r.s("Access mode", v, "access_mode");
        r.s("CIDR", v, "ip_addresses");
        r.i("Size", v, "ipv4_subnet_size");
        r.t("DHCP", first(v, &["subnet_dhcp_config.mode", "dhcp_config.enable_dhcp"]));
        r.s("VLAN extension", v, "vlan_extension.vlan_id");
        r.s("ID", v, "id");
    }));

    // security
    out.push(ctx.sheet_ordered("nsxDfwPolicy", d.list("dfw_policies"), |r, v| {
        r.s("Policy", v, "display_name");
        r.s("Category", v, "category");
        r.i("Sequence", v, "sequence_number");
        r.t("Applied to", join(v, "scope", |s| last_seg(&text(Some(s)))));
        r.b("Stateful", v, "stateful");
        r.b("TCP strict", v, "tcp_strict");
        r.b("Locked", v, "locked");
        r.n("Rules", if v.is_null() { None } else { Some(d.list("dfw_rules").iter().filter(|x| text(at(x, "_policy.name")) == first(v, &["display_name", "id"])).count() as i64) });
    }));
    let rule = |r: &mut R, v: &Value| {
        r.s("Policy", v, "_policy.name");
        r.s("Category", v, "_policy.category");
        r.s("Rule", v, "display_name");
        r.i("Sequence", v, "sequence_number");
        r.t("Sources", join(v, "source_groups", |g| last_seg(&text(Some(g)))));
        r.t("Destinations", join(v, "destination_groups", |g| last_seg(&text(Some(g)))));
        r.t("Services", join(v, "services", |g| last_seg(&text(Some(g)))));
        r.t("Applied to", join(v, "scope", |g| last_seg(&text(Some(g)))));
        r.s("Action", v, "action");
        r.s("Direction", v, "direction");
        r.b("Logged", v, "logged");
        r.b("Disabled", v, "disabled");
        r.s("Rule ID", v, "rule_id");
    };
    out.push(ctx.sheet_ordered("nsxDfwRule", d.list("dfw_rules"), rule));
    out.push(ctx.sheet_ordered("nsxGatewayRule", d.list("gw_rules"), rule));

    out.push(ctx.sheet("nsxGroup", d.list("groups"), |r, v| {
        r.s("Group", v, "display_name");
        r.t("Criteria", join(v, "expression", |e| match text(e.get("resource_type")).as_str() {
            "Condition" => format!("{} {} {} {}", text(e.get("member_type")), text(e.get("key")), text(e.get("operator")), text(e.get("value"))),
            "IPAddressExpression" => format!("IPs {}", text(e.get("ip_addresses"))),
            "PathExpression" => format!("members {}", join(e, "paths", |p| last_seg(&text(Some(p))))),
            "ConjunctionOperator" => text(e.get("conjunction_operator")),
            x => x.to_string(),
        }));
        r.s("Group type", v, "group_type");
        r.s("Description", v, "description");
    }));

    out.push(ctx.sheet("nsxNatRule", d.list("nat_rules"), |r, v| {
        r.s("Gateway", v, "_gw.name");
        r.s("Tier", v, "_gw.tier");
        r.s("Rule", v, "display_name");
        r.s("Action", v, "action");
        r.i("Sequence", v, "sequence_number");
        r.s("Source", v, "source_network");
        r.s("Destination", v, "destination_network");
        r.s("Translated", v, "translated_network");
        r.s("Translated ports", v, "translated_ports");
        r.s("Firewall match", v, "firewall_match");
        r.b("Enabled", v, "enabled");
        r.b("Logging", v, "logging");
    }));

    out.push(ctx.sheet("nsxCertificate", d.list("certificates"), |r, v| {
        r.s("Name", v, "display_name");
        r.t("Used by", join(v, "used_by", |u| format!("{} {}", text(u.get("service_types")), text(u.get("node_id"))).trim().to_string()));
        cert_columns(r, &text(v.get("pem_encoded")));
        r.s("ID", v, "id");
    }));

    out.push(ctx.sheet("nsxLicense", d.list("licenses"), |r, v| {
        r.s("Description", v, "description");
        r.s("License key", v, "license_key");
        r.s("Capacity type", v, "capacity_type");
        r.i("Quantity", v, "quantity");
        r.put("Expiry", true, Cell::date(epoch_ms(v.get("expiry")).and_then(crate::util::from_millis)));
        r.b("Evaluation", v, "is_eval");
        r.b("Expired", v, "is_expired");
        r.s("Product version", v, "product_version");
        r.s("Features", v, "features");
    }));

    out.push(ctx.sheet("nsxRoleBinding", d.list("role_bindings"), |r, v| {
        r.s("Name", v, "name");
        r.s("Type", v, "type");
        r.s("Identity source", v, "identity_source_type");
        r.t("Roles", join(v, "roles", |x| text(x.get("role"))));
        r.t("Roles per project", join(v, "roles_for_paths", |p| format!("{}: {}", last_seg(&text(p.get("path"))), join(p, "roles", |x| text(x.get("role"))))));
    }));

    out.push(ctx.sheet("nsxIdentitySource", d.list("ldap"), |r, v| {
        r.s("Name", v, "display_name");
        r.s("Type", v, "resource_type");
        r.s("Domain", v, "domain_name");
        r.s("Base DN", v, "base_dn");
        r.t("Servers", join(v, "ldap_servers", |s| text(s.get("url"))));
        r.s("Alternative domains", v, "alternative_domain_names");
    }));

    out.push(ctx.sheet_ordered("nsxAlarm", d.list("alarms"), |r, v| {
        r.s("Feature", v, "feature_name");
        r.s("Event", v, "event_type");
        r.s("Severity", v, "severity");
        r.s("Node", v, "node_display_name");
        r.s("Entity", v, "entity_id");
        r.s("Description", v, "description");
        r.put("Last reported", true, Cell::date(epoch_ms(v.get("last_reported_time")).and_then(crate::util::from_millis)));
        r.s("Status", v, "status");
    }));
    out
}

/// A host name through the anonymizer of the row's context.
fn ctx_host(r: &R, name: &str) -> String {
    r.ctx.host(name)
}

pub fn health(d: &Data, ctx: &Ctx) -> Vec<Value> {
    let mut h = Vec::new();
    let st = d.obj("cluster_status");
    let overall = first(st, &["detailed_cluster_status.overall_status", "mgmt_cluster_status.status"]);
    if !overall.is_empty() && overall != "STABLE" {
        h.push(finding(ctx.server.clone(), "Manager cluster", "Critical", format!("cluster status {overall}")));
    }
    let n = manager_nodes(d).len();
    if n == 2 {
        h.push(finding(ctx.server.clone(), "Manager cluster", "Warning", "2 manager nodes: a cluster needs 1 or 3 nodes for quorum"));
    }
    if n >= 3 && first(d.obj("vip"), &["ip_address", "ip6_address"]).is_empty() {
        h.push(finding(ctx.server.clone(), "Manager cluster", "Info", "no cluster virtual IP is set"));
    }
    if d.has("backup") && boolean(at(d.obj("backup"), "backup_enabled")) != Some(true) {
        h.push(finding(ctx.server.clone(), "Backup", "Warning", "scheduled backups are not enabled"));
    }
    let (t, ok, err) = last_backup(d);
    if ok == Some(false) {
        h.push(finding(ctx.server.clone(), "Backup", "Warning", format!("the last backup failed: {err}")));
    } else if let Some(days) = ctx.days_to(t).map(|x| -x).filter(|x| *x > 2) {
        h.push(finding(ctx.server.clone(), "Backup", "Warning", format!("the last backup is {days} days old")));
    }
    for cm in d.list("compute_managers") {
        let s = text(at(cm, "_status.connection_status"));
        if !s.is_empty() && s != "UP" {
            h.push(finding(text(cm.get("display_name")), "Compute manager", "Critical", format!("connection {s} {}", text(at(cm, "_status.connection_status_details"))).trim().to_string()));
        }
    }
    let state_of: HashMap<String, &Value> = d.list("tn_state").iter().map(|s| (text(s.get("transport_node_id")), s)).collect();
    for (list, kind) in [("host_tns", "Host transport node"), ("edge_tns", "Edge node")] {
        for tn in d.list(list) {
            if let Some(s) = state_of.get(&text(tn.get("id"))) {
                let st = text(s.get("state"));
                if !st.is_empty() && st != "success" {
                    let name = first(tn, &["node_deployment_info.fqdn", "display_name"]);
                    let name = if list == "host_tns" { ctx.host(&name) } else { name };
                    h.push(finding(name, kind, "Warning", format!("state {st} ({})", text(at(s, "node_deployment_state.state")))));
                }
            }
        }
    }
    for e in d.list("edge_clusters") {
        let m = arr(e, "members").len();
        if m < 2 {
            h.push(finding(text(e.get("display_name")), "Edge cluster", "Warning", format!("{m} edge node(s): no edge redundancy")));
        }
    }
    for c in d.list("certificates") {
        if let Some((_, _, _, na)) = crate::jsheet::cert_info(&text(c.get("pem_encoded"))) {
            let days = ctx.days_to(Some(na * 1000));
            match ctx.expiry_state(days) {
                "Expired" => h.push(finding(text(c.get("display_name")), "Certificate", "Critical", format!("expired {} days ago", -days.unwrap_or(0)))),
                "Expiring" => h.push(finding(text(c.get("display_name")), "Certificate", "Warning", format!("expires in {} days", days.unwrap_or(0)))),
                _ => {}
            }
        }
    }
    for l in d.list("licenses") {
        if boolean(l.get("is_expired")) == Some(true) {
            h.push(finding(text(l.get("description")), "License", "Warning", "license expired"));
        }
    }
    for a in d.list("alarms") {
        h.push(finding(first(a, &["node_display_name", "entity_id"]), &format!("Alarm: {}", text(a.get("feature_name"))), severity(&text(a.get("severity"))), format!("{} {}", text(a.get("event_type")), text(a.get("description"))).trim().to_string()));
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subnet_text() {
        let v = json!({"subnets": [{"ip_addresses": ["10.0.0.2"], "prefix_len": 24}, {"ip_addresses": ["10.0.1.2", "10.0.1.3"], "prefix_len": 28}]});
        assert_eq!(subnets(&v, "subnets"), "10.0.0.2/24, 10.0.1.2/28, 10.0.1.3/28");
        assert_eq!(severity("HIGH"), "Critical");
        assert_eq!(schedule_text(&json!({"resource_type": "IntervalBackupSchedule", "seconds_between_backups": 3600})), "every 60 min");
    }
}
