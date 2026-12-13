//! SDDC Manager (`collect --source sddcm`, VCF 5.x and 9.x): the workload domains, clusters and
//! their distributed switches, hosts, network pools, vCenters, NSX clusters, edge clusters,
//! application virtual networks, the system settings (DNS, NTP, proxy, depot, backup,
//! certificate authorities), certificates per domain, releases, cluster images and users.
//!
//! Sign-in: `POST /v1/tokens` (an SSO account with the VIEWER role reads everything collected).

use super::{date_columns, epoch_ms, finding, Client, Ctx, Data, Paging};
use crate::input::Target;
use crate::jsheet::{arr, at, boolean, first, int, join, text, Built};
use crate::log::Log;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::sync::Arc;

pub const TEMPLATE: &str = "fqdn,ip,username,password,port\n\
# collect with --source sddcm; SDDC Manager of each VCF instance, an SSO account with the VIEWER role\n\
sddc-manager.example.local,10.0.0.50,viewer@vsphere.local,ChangeMe!\n";

pub async fn login(t: &Target, http: &reqwest::Client, log: Arc<Log>) -> Result<Client> {
    let mut c = Client::new(http, t, log);
    let r = http
        .post(format!("{}/v1/tokens", c.base))
        .header("Accept", "application/json")
        .json(&json!({"username": t.username, "password": t.password}))
        .send()
        .await
        .map_err(|e| anyhow!("cannot reach SDDC Manager: {}", c.explain(&e)))?;
    let st = r.status().as_u16();
    let body: Value = r.json().await.unwrap_or(Value::Null);
    match st {
        200..=299 => {}
        401 | 403 => bail!("login failed for {}: wrong user name or password, or the account has no SDDC Manager role", t.username),
        404 => bail!("{}/v1/tokens answered HTTP 404: this does not look like SDDC Manager", c.base),
        _ => bail!("login failed for {}: HTTP {st} {}", t.username, text(body.get("message"))),
    }
    let token = text(body.get("accessToken"));
    if token.is_empty() {
        bail!("login answered without an access token: this does not look like SDDC Manager");
    }
    c.header("Authorization", format!("Bearer {token}"));
    let mgrs = c.list("SDDC Manager", "/v1/sddc-managers", Paging::One("elements")).await.unwrap_or_default();
    c.version = mgrs.first().map(|m| text(m.get("version"))).unwrap_or_default();
    c.info = json!({"managers": mgrs});
    Ok(c)
}

pub async fn check(c: &Client) -> String {
    let d = super::count_of(c, "domains", "/v1/domains", Paging::One("elements")).await;
    let h = super::count_of(c, "hosts", "/v1/hosts", Paging::One("elements")).await;
    format!("{d}, {h}")
}

pub async fn fetch(c: &Client) -> Data {
    let mut d = Data::default();
    d.set_list("managers", arr(&c.info, "managers").into_iter().cloned().collect());
    for (k, what, path, paging) in [
        ("services", "VCF services", "/v1/vcf-services", Paging::One("elements")),
        ("domains", "workload domains", "/v1/domains", Paging::One("elements")),
        ("clusters", "clusters", "/v1/clusters", Paging::One("elements")),
        ("hosts", "hosts", "/v1/hosts", Paging::One("elements")),
        ("network_pools", "network pools", "/v1/network-pools", Paging::One("elements")),
        ("vcenters", "vCenters", "/v1/vcenters", Paging::One("elements")),
        ("nsx_clusters", "NSX clusters", "/v1/nsxt-clusters", Paging::One("elements")),
        ("edge_clusters", "edge clusters", "/v1/edge-clusters", Paging::One("elements")),
        ("avns", "application virtual networks", "/v1/avns", Paging::One("elements")),
        ("cas", "certificate authorities", "/v1/certificate-authorities", Paging::One("elements")),
        ("releases", "releases", "/v1/releases", Paging::One("elements")),
        ("personas", "cluster images", "/v1/personas", Paging::One("elements")),
        ("users", "users", "/v1/users", Paging::One("elements")),
    ] {
        if let Some(v) = c.list(what, path, paging).await {
            d.set_list(k, v);
        }
    }
    for (k, what, path) in [
        ("backup", "backup configuration", "/v1/system/backup-configuration"),
        ("depot", "depot settings", "/v1/system/settings/depot"),
        ("dns", "DNS configuration", "/v1/system/dns-configuration"),
        ("ntp", "NTP configuration", "/v1/system/ntp-configuration"),
        ("proxy", "proxy configuration", "/v1/system/proxy-configuration"),
    ] {
        if let Some(v) = c.value(what, path).await {
            d.set_obj(k, v);
        }
    }
    let vds = c.each("cluster distributed switches", d.list("clusters"), Paging::One("elements"), |p| Some(format!("/v1/clusters/{}/vdses", text(p.get("id")))), |p, it| it["_cluster"] = json!(text(p.get("name")))).await;
    d.set_list("vds", vds);
    let certs = c.each("certificates", d.list("domains"), Paging::One("elements"), |p| Some(format!("/v1/domains/{}/resource-certificates", text(p.get("id")))), |p, it| it["_domain"] = json!(text(p.get("name")))).await;
    d.set_list("certificates", certs);
    d
}

pub fn counts(d: &Data) -> Vec<(&'static str, usize)> {
    vec![("domains", d.list("domains").len()), ("clusters", d.list("clusters").len()), ("hosts", d.list("hosts").len()), ("network pools", d.list("network_pools").len()), ("NSX clusters", d.list("nsx_clusters").len())]
}

fn by_id<'d>(items: &'d [Value], id: &str) -> Option<&'d Value> {
    if id.is_empty() {
        return None;
    }
    items.iter().find(|x| text(x.get("id")) == id)
}

fn domain_of_cluster(d: &Data, cid: &str) -> String {
    d.list("domains").iter().find(|dm| arr(dm, "clusters").iter().any(|c| text(c.get("id")) == cid)).map(|dm| text(dm.get("name"))).unwrap_or_default()
}

fn name_of(items: &[Value], id: &str) -> String {
    by_id(items, id).map(|x| first(x, &["name", "fqdn", "vipFqdn"])).unwrap_or_default()
}

fn host_ip(h: &Value, kind: &str) -> String {
    join(h, "ipAddresses", |a| if text(a.get("type")).eq_ignore_ascii_case(kind) { text(a.get("ipAddress")) } else { String::new() })
}

fn schedule(s: &Value) -> String {
    let f = text(s.get("frequency"));
    let at_ = format!("{:02}:{:02}", int(s.get("hourOfTheDay")).unwrap_or(0), int(s.get("minuteOfTheHour")).unwrap_or(0));
    let days = text(s.get("daysOfWeek"));
    let mut t = match f.as_str() {
        "HOURLY" => format!("hourly at :{:02}", int(s.get("minuteOfTheHour")).unwrap_or(0)),
        "WEEKLY" => format!("weekly {days} at {at_}"),
        "" => String::new(),
        x => format!("{} at {at_}", x.to_lowercase()),
    };
    if boolean(s.get("takeBackupOnStateChange")) == Some(true) {
        t.push_str(", on state change");
    }
    t
}

pub fn sheets(d: &Data, ctx: &Ctx) -> Vec<Built> {
    let mut out = Vec::new();
    let mgr = d.list("managers").first().cloned().unwrap_or(Value::Null);
    let b = d.obj("backup");
    let loc = arr(b, "backupLocations").first().map(|x| (*x).clone()).unwrap_or(Value::Null);
    let hosts = d.list("hosts");
    let site = json!({
        "version": text(mgr.get("version")), "fqdn": text(mgr.get("fqdn")), "ip": text(mgr.get("ipAddress")),
        "dns": join(d.obj("dns"), "dnsServers", |s| text(s.get("ipAddress"))), "ntp": join(d.obj("ntp"), "ntpServers", |s| text(s.get("ipAddress"))),
        "proxy": at(d.obj("proxy"), "isEnabled"), "proxyAt": format!("{}:{}", text(at(d.obj("proxy"), "host")), text(at(d.obj("proxy"), "port"))).trim_matches(':').to_string(),
        "depotUser": first(d.obj("depot"), &["vmwareAccount.username"]), "depotStatus": text(at(d.obj("depot"), "vmwareAccount.status")),
        "offline": at(d.obj("depot"), "depotConfiguration.isOfflineDepot"), "offlineAt": text(at(d.obj("depot"), "depotConfiguration.hostname")),
        "backupTarget": format!("{} {}", text(loc.get("server")), text(loc.get("directoryPath"))).trim().to_string(), "backupProtocol": text(loc.get("protocol")),
        "backupSchedule": join(b, "backupSchedules", schedule), "backupRetention": join(b, "backupSchedules", |s| text(at(s, "retentionPolicy.numberOfMostRecentBackups"))),
        "cas": join(&json!({"x": d.list("cas")}), "x", |c| text(c.get("id"))), "domains": d.list("domains").len(), "clusters": d.list("clusters").len(),
        "hosts": hosts.len(), "free": hosts.iter().filter(|h| text(h.get("status")).starts_with("UNASSIGNED")).count(),
    });
    out.push(ctx.sheet_ordered("sddcmManager", &[site], |r, v| {
        r.s("SDDC Manager version", v, "version");
        r.s("FQDN", v, "fqdn");
        r.s("IP address", v, "ip");
        r.s("DNS servers", v, "dns");
        r.s("NTP servers", v, "ntp");
        r.b("Proxy enabled", v, "proxy");
        r.s("Proxy", v, "proxyAt");
        r.s("Depot account", v, "depotUser");
        r.s("Depot account status", v, "depotStatus");
        r.b("Offline depot", v, "offline");
        r.s("Offline depot host", v, "offlineAt");
        r.s("Backup target", v, "backupTarget");
        r.s("Backup protocol", v, "backupProtocol");
        r.s("Backup schedule", v, "backupSchedule");
        r.s("Backups kept", v, "backupRetention");
        r.s("Certificate authorities", v, "cas");
        r.i("Workload domains", v, "domains");
        r.i("Clusters", v, "clusters");
        r.i("Hosts", v, "hosts");
        r.i("Unassigned hosts", v, "free");
    }));

    out.push(ctx.sheet("sddcmService", d.list("services"), |r, v| {
        r.s("Service", v, "name");
        r.s("Version", v, "version");
        r.s("Status", v, "status");
    }));

    out.push(ctx.sheet("sddcmDomain", d.list("domains"), |r, v| {
        r.s("Domain", v, "name");
        r.s("Type", v, "type");
        r.s("Status", v, "status");
        r.t("vCenter", join(v, "vcenters", |x| text(x.get("fqdn"))));
        r.t("NSX Manager", first(v, &["nsxtCluster.vipFqdn", "nsxtCluster.vip"]));
        r.n("Clusters", if v.is_null() { None } else { Some(arr(v, "clusters").len() as i64) });
        r.s("SSO domain", v, "ssoName");
        r.b("Management SSO domain", v, "isManagementSsoDomain");
        r.s("Upgrade state", v, "upgradeState");
        r.s("ID", v, "id");
    }));

    out.push(ctx.sheet("sddcmCluster", d.list("clusters"), |r, v| {
        r.s("Cluster", v, "name");
        r.t("Domain", if v.is_null() { String::new() } else { domain_of_cluster(d, &text(v.get("id"))) });
        r.n("Hosts", if v.is_null() { None } else { Some(arr(v, "hosts").len() as i64) });
        r.s("Primary datastore", v, "primaryDatastoreName");
        r.s("Datastore type", v, "primaryDatastoreType");
        r.b("Default cluster", v, "isDefault");
        r.b("Stretched", v, "isStretched");
        r.b("Image based (vLCM)", v, "isImageBased");
        r.s("Status", v, "status");
        r.s("ID", v, "id");
    }));

    out.push(ctx.sheet("sddcmVds", d.list("vds"), |r, v| {
        r.s("Cluster", v, "_cluster");
        r.s("Distributed switch", v, "name");
        r.i("MTU", v, "mtu");
        r.t("Uplinks", first(v, &["uplinks", "vmnics"]));
        r.b("Used by NSX", v, "isUsedByNsxt");
        r.s("NSX mode", v, "nsxtSwitchConfig.hostSwitchOperationalMode");
        r.t("NSX transport zones", join(v, "nsxtSwitchConfig.transportZones", |z| format!("{} ({})", text(z.get("name")), text(z.get("transportType")))));
        r.t("Network I/O control", join(v, "niocBandwidthAllocations", |n| format!("{}: {}", text(n.get("type")), first(n, &["niocTrafficResourceAllocation.sharesInfo.level", "niocTrafficResourceAllocation.sharesInfo.shares"]))));
        r.n("Port groups", if v.is_null() { None } else { Some(arr(v, "portGroups").len() as i64) });
    }));

    let mut pgs = Vec::new();
    for s in d.list("vds") {
        for p in arr(s, "portGroups") {
            let mut x = p.clone();
            x["_cluster"] = s["_cluster"].clone();
            x["_vds"] = json!(text(s.get("name")));
            pgs.push(x);
        }
    }
    out.push(ctx.sheet("sddcmPortGroup", &pgs, |r, v| {
        r.s("Cluster", v, "_cluster");
        r.s("Distributed switch", v, "_vds");
        r.s("Port group", v, "name");
        r.s("Traffic", v, "transportType");
        r.s("Active uplinks", v, "activeUplinks");
        r.s("Standby uplinks", v, "standbyUplinks");
        r.s("Teaming policy", v, "teamingPolicy");
        r.i("VLAN", v, "vlanId");
    }));

    out.push(ctx.sheet("sddcmHost", hosts, |r, v| {
        let fq = text(v.get("fqdn"));
        r.t("Host", r.ctx.host(&fq));
        r.t("Domain", name_of(d.list("domains"), &text(at(v, "domain.id"))));
        r.t("Cluster", name_of(d.list("clusters"), &text(at(v, "cluster.id"))));
        r.s("Status", v, "status");
        r.s("ESX version", v, "esxiVersion");
        r.t("Management IP", r.ctx.ip(&host_ip(v, "MANAGEMENT")));
        r.t("vMotion IP", r.ctx.ip(&host_ip(v, "VMOTION")));
        r.t("vSAN IP", r.ctx.ip(&host_ip(v, "VSAN")));
        r.t("Network pool", first(v, &["networkPool.name", "networkpool.name"]));
        r.s("Vendor", v, "hardwareVendor");
        r.s("Model", v, "hardwareModel");
        r.t("CPU cores", first(v, &["cpu.cores", "cpu.cpuCores"]));
        r.t("Memory (MB)", first(v, &["memory.totalCapacityMB"]));
        r.t("Storage (MB)", first(v, &["storage.totalCapacityMB"]));
        r.t("Physical NICs", join(v, "physicalNics", |n| format!("{} {}", text(n.get("deviceName")), text(n.get("speed"))).trim().to_string()));
        r.s("Storage type", v, "compatibleStorageType");
    }));

    let mut nets = Vec::new();
    for p in d.list("network_pools") {
        for n in arr(p, "networks") {
            let mut x = n.clone();
            x["_pool"] = json!(text(p.get("name")));
            nets.push(x);
        }
    }
    out.push(ctx.sheet("sddcmNetworkPool", &nets, |r, v| {
        r.s("Network pool", v, "_pool");
        r.s("Network type", v, "type");
        r.i("VLAN", v, "vlanId");
        r.i("MTU", v, "mtu");
        r.s("Subnet", v, "subnet");
        r.s("Mask", v, "mask");
        r.s("Gateway", v, "gateway");
        r.t("IP ranges", join(v, "ipPools", |x| format!("{}-{}", text(x.get("start")), text(x.get("end")))));
    }));

    out.push(ctx.sheet("sddcmVcenter", d.list("vcenters"), |r, v| {
        r.s("vCenter", v, "fqdn");
        r.s("IP address", v, "ipAddress");
        r.s("Version", v, "version");
        r.t("Domain", name_of(d.list("domains"), &text(at(v, "domain.id"))));
        r.s("ID", v, "id");
    }));

    out.push(ctx.sheet("sddcmNsxCluster", d.list("nsx_clusters"), |r, v| {
        r.t("NSX Manager", first(v, &["vipFqdn", "vip"]));
        r.s("VIP", v, "vip");
        r.s("Version", v, "version");
        r.s("Status", v, "status");
        r.t("Domains", join(v, "domains", |x| text(x.get("name"))));
        r.t("Nodes", join(v, "nodes", |x| first(x, &["fqdn", "name"])));
        r.t("Node IPs", join(v, "nodes", |x| text(x.get("ipAddress"))));
        r.b("Shared", v, "isShareable");
    }));

    out.push(ctx.sheet("sddcmEdgeCluster", d.list("edge_clusters"), |r, v| {
        r.s("Edge cluster", v, "name");
        r.t("NSX Manager", name_of(d.list("nsx_clusters"), &text(at(v, "nsxtCluster.id"))));
        r.t("Edge nodes", join(v, "edgeNodes", |x| first(x, &["hostname", "name"])));
        r.s("ID", v, "id");
    }));

    out.push(ctx.sheet("sddcmAvn", d.list("avns"), |r, v| {
        r.s("Network", v, "name");
        r.s("Region type", v, "regionType");
        r.s("Subnet", v, "subnet");
        r.s("Mask", v, "subnetMask");
        r.s("Gateway", v, "gateway");
        r.i("MTU", v, "mtu");
        r.s("Router", v, "routerName");
        r.s("Domain name", v, "domainName");
        r.s("Port group", v, "portGroupName");
    }));

    out.push(ctx.sheet("sddcmCertificate", d.list("certificates"), |r, v| {
        r.s("Domain", v, "_domain");
        r.t("Resource", first(v, &["issuedTo", "subject"]));
        date_columns(r, &first(v, &["subject", "issuedTo"]), &text(v.get("issuedBy")), epoch_ms(v.get("notBefore")), epoch_ms(v.get("notAfter")));
        r.s("Status", v, "expirationStatus");
    }));

    out.push(ctx.sheet("sddcmCa", d.list("cas"), |r, v| {
        r.s("Type", v, "id");
        r.s("Server", v, "serverUrl");
        r.s("Template", v, "templateName");
        r.s("Common name", v, "commonName");
        r.s("Account", v, "username");
    }));

    out.push(ctx.sheet("sddcmRelease", d.list("releases"), |r, v| {
        r.s("Product", v, "product");
        r.s("Version", v, "version");
        r.s("Release date", v, "releaseDate");
        r.s("Minimum compatible VCF", v, "minCompatibleVcfVersion");
        r.b("Applicable", v, "isApplicable");
        r.t("Bill of materials", join(v, "bom", |x| format!("{} {}", text(x.get("name")), text(x.get("version")))));
    }));

    out.push(ctx.sheet("sddcmImage", d.list("personas"), |r, v| {
        r.s("Image", v, "name");
        r.t("ESX version", first(v, &["softwareInfo.baseImage.version", "version"]));
        r.t("Vendor add-on", first(v, &["softwareInfo.addOn.name", "softwareInfo.addOn.displayName"]));
        r.t("Components", join(v, "softwareInfo.components", |x| text(x.get("name"))));
        r.s("ID", v, "id");
    }));

    out.push(ctx.sheet("sddcmUser", d.list("users"), |r, v| {
        r.s("Name", v, "name");
        r.s("Domain", v, "domain");
        r.s("Type", v, "type");
        r.s("Role", v, "role.name");
    }));
    out
}

pub fn health(d: &Data, ctx: &Ctx) -> Vec<Value> {
    let mut h = Vec::new();
    for s in d.list("services") {
        let st = text(s.get("status"));
        if !st.is_empty() && !matches!(st.as_str(), "UP" | "ACTIVE" | "RUNNING") {
            h.push(finding(text(s.get("name")), "VCF service", "Critical", format!("status {st}")));
        }
    }
    for (list, kind) in [("domains", "Workload domain"), ("clusters", "Cluster")] {
        for x in d.list(list) {
            let st = text(x.get("status"));
            if !st.is_empty() && st != "ACTIVE" {
                h.push(finding(text(x.get("name")), kind, "Warning", format!("status {st}")));
            }
        }
    }
    for x in d.list("hosts") {
        let st = text(x.get("status"));
        if st.contains("UNUSEABLE") || st.contains("UNUSABLE") || st == "ERROR" {
            h.push(finding(ctx.host(&text(x.get("fqdn"))), "Host", "Warning", format!("status {st}")));
        }
    }
    if d.has("backup") && arr(d.obj("backup"), "backupLocations").is_empty() {
        h.push(finding(ctx.server.clone(), "Backup", "Warning", "no backup location is configured"));
    }
    for c in d.list("certificates") {
        let days = ctx.days_to(epoch_ms(c.get("notAfter"))).or_else(|| int(c.get("numberOfDaysToExpire")));
        let name = first(c, &["issuedTo", "subject"]);
        match ctx.expiry_state(days) {
            "Expired" => h.push(finding(name, "Certificate", "Critical", format!("expired {} days ago", -days.unwrap_or(0)))),
            "Expiring" => h.push(finding(name, "Certificate", "Warning", format!("expires in {} days", days.unwrap_or(0)))),
            _ => {}
        }
    }
    h
}
