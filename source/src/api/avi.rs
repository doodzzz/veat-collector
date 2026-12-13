//! Avi Load Balancer (`collect --source avi`, the Avi Controller cluster): the controller
//! cluster and system settings, clouds, Service Engine groups and Service Engines, virtual
//! services with their VIPs, pools, networks, IPAM/DNS profiles, VRF contexts, certificates
//! (never their keys), backup, authentication profiles and licensing, across all tenants.
//!
//! Sign-in: `POST /login` (session cookie and CSRF token); reads use `X-Avi-Tenant: *`.

use super::{date_columns, epoch_ms, finding, join_texts, Client, Ctx, Data, Paging};
use crate::input::Target;
use crate::jsheet::{arr, at, boolean, first, join, text, Built};
use crate::log::Log;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::sync::Arc;

pub const TEMPLATE: &str = "fqdn,ip,username,password,port\n\
# collect with --source avi; the Avi Controller cluster address, an account with a read-only role on all tenants\n\
avi-ctrl.example.local,10.0.0.70,svc-veat,ChangeMe!\n";

pub async fn login(t: &Target, http: &reqwest::Client, log: Arc<Log>) -> Result<Client> {
    let mut c = Client::new(http, t, log);
    let r = http
        .post(format!("{}/login", c.base))
        .header("Accept", "application/json")
        .json(&json!({"username": t.username, "password": t.password}))
        .send()
        .await
        .map_err(|e| anyhow!("cannot reach the Avi Controller: {}", c.explain(&e)))?;
    let st = r.status().as_u16();
    let csrf = r
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|h| h.to_str().ok())
        .find_map(|s| s.split(';').next().and_then(|kv| kv.trim().strip_prefix("csrftoken=")).map(String::from));
    let body: Value = r.json().await.unwrap_or(Value::Null);
    match st {
        200..=299 => {}
        401 | 403 => bail!("login failed for {}: wrong user name or password", t.username),
        404 => bail!("{}/login answered HTTP 404: this does not look like an Avi Controller", c.base),
        _ => bail!("login failed for {}: HTTP {st}", t.username),
    }
    let mut version = first(&body, &["version.Version", "version.version"]);
    c.header("X-Avi-Tenant", "*");
    c.header("Referer", c.base.clone());
    if let Some(x) = csrf {
        c.header("X-CSRFToken", x);
    }
    if version.is_empty()
        && let Some(v) = c.value("controller version", "/api/initial-data").await
    {
        version = first(&v, &["version.Version", "version.version"]);
    }
    if !version.is_empty() {
        // The API version asked for: the controller's own release (major.minor.patch).
        let api: String = version.split('.').take(3).collect::<Vec<_>>().join(".");
        c.header("X-Avi-Version", api);
    }
    c.version = version;
    c.on_logout(reqwest::Method::POST, "/logout");
    c.info = json!({"user": body.get("user").cloned().unwrap_or(Value::Null)});
    Ok(c)
}

pub async fn check(c: &Client) -> String {
    let vs = super::count_of(c, "virtual services", "/api/virtualservice?page_size=1", Paging::Next).await;
    let se = super::count_of(c, "Service Engines", "/api/serviceengine?page_size=1", Paging::Next).await;
    format!("{vs}, {se}")
}

/// `{config, runtime, health_score}` inventory items as the config with `_runtime` and `_health`.
fn flatten(items: Vec<Value>) -> Vec<Value> {
    items
        .into_iter()
        .map(|it| match it.get("config") {
            Some(cfg) => {
                let mut v = cfg.clone();
                v["_runtime"] = it.get("runtime").cloned().unwrap_or(Value::Null);
                v["_health"] = it.get("health_score").cloned().unwrap_or(Value::Null);
                v
            }
            None => it,
        })
        .collect()
}

pub async fn fetch(c: &Client) -> Data {
    let mut d = Data::default();
    for (k, what, path) in [
        ("cluster", "controller cluster", "/api/cluster"),
        ("runtime", "controller cluster runtime", "/api/cluster/runtime"),
        ("system", "system configuration", "/api/systemconfiguration"),
        ("licensing", "licensing", "/api/licensing"),
    ] {
        if let Some(v) = c.value(what, path).await {
            d.set_obj(k, v);
        }
    }
    for (k, what, inv, plain) in [
        ("ses", "Service Engines", Some("/api/serviceengine-inventory?include_name=true"), "/api/serviceengine?include_name=true"),
        ("vss", "virtual services", Some("/api/virtualservice-inventory?include_name=true"), "/api/virtualservice?include_name=true"),
        ("pools", "pools", Some("/api/pool-inventory?include_name=true"), "/api/pool?include_name=true"),
        ("clouds", "clouds", None, "/api/cloud?include_name=true"),
        ("segs", "Service Engine groups", None, "/api/serviceenginegroup?include_name=true"),
        ("vsvips", "VS VIPs", None, "/api/vsvip?include_name=true"),
        ("networks", "networks", None, "/api/network?include_name=true"),
        ("ipamdns", "IPAM/DNS profiles", None, "/api/ipamdnsproviderprofile?include_name=true"),
        ("certs", "certificates", None, "/api/sslkeyandcertificate?include_name=true"),
        ("vrfs", "VRF contexts", None, "/api/vrfcontext?include_name=true"),
        ("backups", "backup configurations", None, "/api/backupconfiguration?include_name=true"),
        ("schedulers", "backup schedulers", None, "/api/scheduler?include_name=true"),
        ("tenants", "tenants", None, "/api/tenant"),
        ("auth", "authentication profiles", None, "/api/authprofile"),
    ] {
        let got = match inv {
            Some(p) => match c.list(what, p, Paging::Next).await {
                Some(v) => Some(flatten(v)),
                None => c.list(what, plain, Paging::Next).await,
            },
            None => c.list(what, plain, Paging::Next).await,
        };
        if let Some(v) = got {
            d.set_list(k, v);
        }
    }
    d
}

pub fn counts(d: &Data) -> Vec<(&'static str, usize)> {
    vec![("clouds", d.list("clouds").len()), ("Service Engine groups", d.list("segs").len()), ("Service Engines", d.list("ses").len()), ("virtual services", d.list("vss").len()), ("pools", d.list("pools").len())]
}

/// The name in a ref (`https://ctrl/api/pool/pool-1#web` -> `web`), else its uuid.
pub fn ref_name(r: &str) -> String {
    match r.rsplit_once('#') {
        Some((_, n)) => n.to_string(),
        None => r.rsplit('/').next().unwrap_or("").to_string(),
    }
}

fn ref_uuid(r: &str) -> String {
    r.split('#').next().unwrap_or("").rsplit('/').next().unwrap_or("").to_string()
}

fn rn(v: &Value, path: &str) -> String {
    ref_name(&text(at(v, path)))
}

fn rns(v: &Value, path: &str) -> String {
    join(v, path, |x| ref_name(&text(Some(x))))
}

fn addr(v: Option<&Value>) -> String {
    v.map(|x| first(x, &["addr", "ip_addr.addr"])).unwrap_or_default()
}

fn vip_of(d: &Data, vs: &Value) -> (String, String) {
    let id = ref_uuid(&text(vs.get("vsvip_ref")));
    let vv = d.list("vsvips").iter().find(|x| text(x.get("uuid")) == id);
    let vips = vv.map(|x| join(x, "vip", |v| join_texts([addr(at(v, "ip_address")), addr(at(v, "floating_ip"))]))).unwrap_or_else(|| join(vs, "vip", |v| addr(at(v, "ip_address"))));
    let fqdn = vv.map(|x| join(x, "dns_info", |d| text(d.get("fqdn")))).unwrap_or_default();
    (vips, fqdn)
}

fn oper(v: &Value) -> String {
    text(at(v, "_runtime.oper_status.state")).trim_start_matches("OPER_").to_string()
}

pub fn sheets(d: &Data, ctx: &Ctx) -> Vec<Built> {
    let mut out = Vec::new();
    let cl = d.obj("cluster");
    let sys = d.obj("system");
    let bk = d.list("backups").first().cloned().unwrap_or(Value::Null);
    let sch = d.list("schedulers").iter().find(|s| text(s.get("run_mode")) != "RUN_MODE_MANUAL").cloned().unwrap_or(Value::Null);
    let site = json!({
        "version": ctx.version, "cluster": text(cl.get("name")), "vip": addr(at(cl, "virtual_ip")), "nodes": arr(cl, "nodes").len(),
        "state": text(at(d.obj("runtime"), "cluster_state.state")).trim_start_matches("CLUSTER_").to_string(),
        "dns": join(sys, "dns_configuration.server_list", |s| text(s.get("addr"))), "search": text(at(sys, "dns_configuration.search_domain")),
        "ntp": join(sys, "ntp_configuration.ntp_servers", |s| addr(s.get("server"))), "tz": text(at(sys, "default_license_tier")),
        "backupRemote": format!("{} {}", text(bk.get("remote_hostname")), text(bk.get("remote_directory"))).trim().to_string(),
        "backupUpload": bk.get("upload_to_remote_host"), "backupKeep": bk.get("maximum_backups_stored"),
        "schedule": if sch.is_null() { String::new() } else { format!("every {} {}", text(sch.get("frequency")), text(sch.get("frequency_unit")).trim_start_matches("SCHEDULER_FREQUENCY_UNIT_").to_lowercase()) },
        "scheduleOn": sch.get("enabled"),
        "tier": first(d.obj("licensing"), &["license_tier", "default_license_tier"]), "tenants": d.list("tenants").len(),
        "clouds": d.list("clouds").len(), "segs": d.list("segs").len(), "ses": d.list("ses").len(), "vss": d.list("vss").len(),
    });
    out.push(ctx.sheet_ordered("aviController", &[site], |r, v| {
        r.s("Avi version", v, "version");
        r.s("Cluster", v, "cluster");
        r.s("Cluster VIP", v, "vip");
        r.i("Controller nodes", v, "nodes");
        r.s("Cluster state", v, "state");
        r.s("DNS servers", v, "dns");
        r.s("DNS search domain", v, "search");
        r.s("NTP servers", v, "ntp");
        r.s("Default license tier", v, "tz");
        r.s("Backup remote", v, "backupRemote");
        r.b("Backup to remote host", v, "backupUpload");
        r.i("Backups kept", v, "backupKeep");
        r.s("Backup schedule", v, "schedule");
        r.b("Backup schedule enabled", v, "scheduleOn");
        r.s("License tier", v, "tier");
        r.i("Tenants", v, "tenants");
        r.i("Clouds", v, "clouds");
        r.i("Service Engine groups", v, "segs");
        r.i("Service Engines", v, "ses");
        r.i("Virtual services", v, "vss");
    }));

    let states = arr(d.obj("runtime"), "node_states");
    let nodes: Vec<Value> = arr(cl, "nodes")
        .into_iter()
        .map(|n| {
            let mut x = n.clone();
            if let Some(s) = states.iter().find(|s| text(s.get("name")) == text(n.get("name"))) {
                x["_state"] = (*s).clone();
            }
            x
        })
        .collect();
    out.push(ctx.sheet("aviControllerNode", &nodes, |r, v| {
        r.s("Node", v, "name");
        r.t("IP address", addr(at(v, "ip")));
        r.s("Role", v, "_state.role");
        r.t("State", text(at(v, "_state.state")).trim_start_matches("CLUSTER_"));
        r.s("Up since", v, "_state.up_since");
    }));

    out.push(ctx.sheet("aviCloud", d.list("clouds"), |r, v| {
        r.s("Cloud", v, "name");
        r.t("Type", text(v.get("vtype")).trim_start_matches("CLOUD_"));
        r.t("Endpoint", first(v, &["vcenter_configuration.vcenter_url", "nsxt_configuration.nsxt_url"]));
        r.t("vCenter data center", first(v, &["vcenter_configuration.datacenter"]));
        r.t("Management network", ref_name(&first(v, &["vcenter_configuration.management_network", "nsxt_configuration.management_network_config.overlay_segment.segment_id", "nsxt_configuration.management_network_config.vlan_segment"])));
        r.t("Transport zone", last_seg_ref(&first(v, &["nsxt_configuration.management_network_config.transport_zone", "nsxt_configuration.data_network_config.transport_zone"])));
        r.t("Data tier-1s", join(v, "nsxt_configuration.data_network_config.tier1_segment_config.manual.tier1_lrs", |t| last_seg_ref(&text(t.get("tier1_lr_id")))));
        r.b("DHCP", v, "dhcp_enabled");
        r.t("IPAM profile", rn(v, "ipam_provider_ref"));
        r.t("DNS profile", rn(v, "dns_provider_ref"));
        r.s("License tier", v, "license_tier");
        r.s("License type", v, "license_type");
    }));

    out.push(ctx.sheet("aviSeGroup", d.list("segs"), |r, v| {
        r.s("SE group", v, "name");
        r.t("Cloud", rn(v, "cloud_ref"));
        r.t("Tenant", rn(v, "tenant_ref"));
        r.t("HA mode", text(v.get("ha_mode")).trim_start_matches("HA_MODE_"));
        r.t("Placement", text(v.get("algo")).trim_start_matches("PLACEMENT_ALGO_"));
        r.b("Active/standby", v, "active_standby");
        r.i("Min SEs", v, "min_se");
        r.i("Max SEs", v, "max_se");
        r.i("Buffer SEs", v, "buffer_se");
        r.i("Max VS per SE", v, "max_vs_per_se");
        r.i("vCPUs per SE", v, "vcpus_per_se");
        r.i("Memory per SE (MB)", v, "memory_per_se");
        r.i("Disk per SE (GB)", v, "disk_per_se");
        r.s("SE name prefix", v, "se_name_prefix");
        r.s("vCenter folder", v, "vcenter_folder");
        r.t("Hosts / clusters", join(v, "vcenter_clusters.cluster_refs", |x| ref_name(&text(Some(x)))));
        r.s("License tier", v, "license_tier");
    }));

    out.push(ctx.sheet("aviServiceEngine", d.list("ses"), |r, v| {
        r.s("Service Engine", v, "name");
        r.t("SE group", rn(v, "se_group_ref"));
        r.t("Cloud", rn(v, "cloud_ref"));
        r.t("Management IP", join(v, "mgmt_vnic.vnic_networks", |n| addr(at(n, "ip.ip_addr"))));
        r.t("Data IPs", join(v, "data_vnics", |n| join(n, "vnic_networks", |x| addr(at(x, "ip.ip_addr")))));
        r.t("Host", rn(v, "host_ref"));
        r.s("Version", v, "_runtime.version");
        r.t("State", oper(v));
        r.t("Power", first(v, &["_runtime.power_state"]).trim_start_matches("OPER_"));
        r.i("Health", v, "_health.health_score");
    }));

    out.push(ctx.sheet("aviVirtualService", d.list("vss"), |r, v| {
        let (vips, fq) = if v.is_null() { (String::new(), String::new()) } else { vip_of(d, v) };
        r.s("Virtual service", v, "name");
        r.t("Tenant", rn(v, "tenant_ref"));
        r.t("Cloud", rn(v, "cloud_ref"));
        r.t("SE group", rn(v, "se_group_ref"));
        r.t("VIP", vips);
        r.t("FQDN", fq);
        r.t("Ports", join(v, "services", |s| format!("{}{}", text(s.get("port")), if boolean(s.get("enable_ssl")) == Some(true) { "/ssl" } else { "" })));
        r.t("Pool", join_texts([rn(v, "pool_ref"), rn(v, "pool_group_ref")]));
        r.t("Application profile", rn(v, "application_profile_ref"));
        r.t("Certificates", rns(v, "ssl_key_and_certificate_refs"));
        r.t("Type", text(v.get("type")).trim_start_matches("VS_TYPE_"));
        r.b("Enabled", v, "enabled");
        r.b("Traffic enabled", v, "traffic_enabled");
        r.t("State", oper(v));
        r.i("Health", v, "_health.health_score");
    }));

    out.push(ctx.sheet("aviPool", d.list("pools"), |r, v| {
        r.s("Pool", v, "name");
        r.t("Tenant", rn(v, "tenant_ref"));
        r.t("Cloud", rn(v, "cloud_ref"));
        r.t("Algorithm", text(v.get("lb_algorithm")).trim_start_matches("LB_ALGORITHM_"));
        r.n("Servers", if v.is_null() { None } else { Some(arr(v, "servers").len() as i64) });
        r.t("Server addresses", r.ctx.ip(&join(v, "servers", |s| addr(at(s, "ip")))));
        r.i("Default port", v, "default_server_port");
        r.t("Health monitors", rns(v, "health_monitor_refs"));
        r.t("Tier-1", last_seg_ref(&text(v.get("tier1_lr"))));
        r.t("State", oper(v));
    }));

    out.push(ctx.sheet("aviNetwork", d.list("networks"), |r, v| {
        r.s("Network", v, "name");
        r.t("Cloud", rn(v, "cloud_ref"));
        r.t("Subnets", join(v, "configured_subnets", |s| format!("{}/{}", addr(at(s, "prefix.ip_addr")), text(at(s, "prefix.mask")))));
        r.t("Static ranges", join(v, "configured_subnets", |s| join(s, "static_ip_ranges", |x| format!("{}-{} {}", addr(at(x, "range.begin")), addr(at(x, "range.end")), text(x.get("type")).trim_start_matches("STATIC_IPS_FOR_").to_lowercase()).trim().to_string())));
        r.b("DHCP", v, "dhcp_enabled");
        r.t("VRF", rn(v, "vrf_context_ref"));
    }));

    out.push(ctx.sheet("aviIpamDns", d.list("ipamdns"), |r, v| {
        r.s("Profile", v, "name");
        r.t("Type", text(v.get("type")).trim_start_matches("IPAMDNS_TYPE_"));
        r.t("Usable networks", join(v, "internal_profile.usable_networks", |n| ref_name(&text(n.get("nw_ref")))));
        r.t("DNS domains", join(v, "internal_profile.dns_service_domain", |n| text(n.get("domain_name"))));
    }));

    out.push(ctx.sheet("aviVrf", d.list("vrfs"), |r, v| {
        r.s("VRF context", v, "name");
        r.t("Cloud", rn(v, "cloud_ref"));
        r.t("Static routes", join(v, "static_routes", |s| format!("{}/{} via {}", addr(at(s, "prefix.ip_addr")), text(at(s, "prefix.mask")), addr(at(s, "next_hop")))));
        r.s("BGP local AS", v, "bgp_profile.local_as");
        r.t("BGP peers", join(v, "bgp_profile.peers", |p| format!("{} AS{}", addr(at(p, "peer_ip")), text(p.get("remote_as")))));
    }));

    out.push(ctx.sheet("aviCertificate", d.list("certs"), |r, v| {
        r.s("Certificate", v, "name");
        r.t("Type", text(v.get("type")).trim_start_matches("SSL_CERTIFICATE_TYPE_"));
        let pem = text(at(v, "certificate.certificate"));
        let info = if pem.is_empty() { None } else { crate::jsheet::cert_info(&pem) };
        let (subject, issuer, nb, na) = match info {
            Some((s, i, a, b)) => (s, i, Some(a * 1000), Some(b * 1000)),
            None => (first(v, &["certificate.subject.common_name"]), first(v, &["certificate.issuer.common_name"]), None, epoch_ms(at(v, "certificate.not_after"))),
        };
        date_columns(r, &subject, &issuer, nb, na);
        r.b("Self signed", v, "certificate.self_signed");
        r.t("Status", text(at(v, "certificate.expiry_status")).trim_start_matches("SSL_CERTIFICATE_"));
    }));

    out.push(ctx.sheet("aviAuthProfile", d.list("auth"), |r, v| {
        r.s("Profile", v, "name");
        r.t("Type", text(v.get("type")).trim_start_matches("AUTH_PROFILE_"));
        r.t("Servers", first(v, &["ldap.server", "saml.idp.metadata_url", "tacacs_plus.server"]));
        r.t("Base DN", first(v, &["ldap.base_dn"]));
    }));

    out.push(ctx.sheet("aviLicense", &arr(d.obj("licensing"), "licenses").into_iter().cloned().collect::<Vec<_>>(), |r, v| {
        r.t("License", first(v, &["license_name", "license_id"]));
        r.s("Tier", v, "tier_type");
        r.t("Cores", first(v, &["cores", "max_ses", "service_cores"]));
        r.s("Expiry", v, "expiry_at");
        r.s("Type", v, "license_type");
    }));
    out
}

fn last_seg_ref(s: &str) -> String {
    super::last_seg(s)
}

pub fn health(d: &Data, ctx: &Ctx) -> Vec<Value> {
    let mut h = Vec::new();
    let st = text(at(d.obj("runtime"), "cluster_state.state"));
    if !st.is_empty() && st != "CLUSTER_UP_HA_ACTIVE" && st != "CLUSTER_UP_NO_HA" {
        h.push(finding(ctx.server.clone(), "Controller cluster", "Critical", format!("cluster state {st}")));
    }
    if st == "CLUSTER_UP_NO_HA" || arr(d.obj("cluster"), "nodes").len() == 1 {
        h.push(finding(ctx.server.clone(), "Controller cluster", "Warning", "one controller node: no controller redundancy"));
    }
    for (list, kind) in [("ses", "Service Engine"), ("vss", "Virtual service"), ("pools", "Pool")] {
        for x in d.list(list) {
            let s = oper(x);
            if !s.is_empty() && s != "UP" && !(list == "vss" && boolean(x.get("enabled")) == Some(false)) {
                h.push(finding(text(x.get("name")), kind, if list == "pools" { "Warning" } else { "Critical" }, format!("state {s} {}", text(at(x, "_runtime.oper_status.reason"))).trim().to_string()));
            }
        }
    }
    if d.has("backups") && d.list("backups").iter().all(|b| boolean(b.get("upload_to_remote_host")) != Some(true)) {
        h.push(finding(ctx.server.clone(), "Backup", "Warning", "backups are not copied to a remote host"));
    }
    for c in d.list("certs") {
        let pem = text(at(c, "certificate.certificate"));
        let na = crate::jsheet::cert_info(&pem).map(|x| x.3 * 1000).or_else(|| epoch_ms(at(c, "certificate.not_after")));
        let days = ctx.days_to(na);
        match ctx.expiry_state(days) {
            "Expired" => h.push(finding(text(c.get("name")), "Certificate", "Critical", format!("expired {} days ago", -days.unwrap_or(0)))),
            "Expiring" => h.push(finding(text(c.get("name")), "Certificate", "Warning", format!("expires in {} days", days.unwrap_or(0)))),
            _ => {}
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refs() {
        assert_eq!(ref_name("https://ctrl/api/pool/pool-1#web"), "web");
        assert_eq!(ref_name("https://ctrl/api/pool/pool-1"), "pool-1");
        assert_eq!(ref_uuid("https://ctrl/api/vsvip/vsvip-9#vip"), "vsvip-9");
        let f = flatten(vec![json!({"config": {"name": "a"}, "runtime": {"oper_status": {"state": "OPER_UP"}}})]);
        assert_eq!(oper(&f[0]), "UP");
    }
}
