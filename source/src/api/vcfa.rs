//! VCF Automation (`collect --source vcfa`, VCF Automation 9.x provider view): organizations
//! (All Apps and VM Apps), regions, zones, Supervisors, region quotas and their namespaces,
//! region storage policies, storage classes, VM classes, provider gateways (centralized
//! connections), IP spaces, edge clusters, content libraries, vCenters, NSX Managers and the
//! organizations' identity providers.
//!
//! Sign-in: a provider session of the System organization (`POST /cloudapi/1.0.0/sessions/
//! provider`, `user@System`), with the API version VCF Automation lists in `/api/versions`.

use super::{finding, join_texts, Client, Ctx, Data, Paging};
use crate::input::Target;
use crate::jsheet::{arr, at, first, join, text, Built};
use crate::log::Log;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::sync::Arc;

pub const TEMPLATE: &str = "fqdn,ip,username,password,port\n\
# collect with --source vcfa; VCF Automation, a provider account of the System organization (name@System)\n\
vcfa.example.local,10.0.0.60,svc-veat@System,ChangeMe!\n";

/// Version numbers: "9.1.0" -> [9, 1, 0]; None for previews ("10.0.0.0-alpha").
fn ver_parts(s: &str) -> Option<Vec<u32>> {
    if s.contains('-') {
        return None;
    }
    s.trim().split('.').map(|p| p.parse().ok()).collect()
}

/// The API version to ask for: VCF Automation numbers its API after the product (9.0.0,
/// 9.1.0); the Cloud Director style numbers (40.0) are only used when nothing else is listed.
pub fn pick_version(list: &[(String, bool)]) -> Option<String> {
    let best = |product: bool, dep: bool| {
        list.iter()
            .filter(|(v, d)| *d == dep && ver_parts(v).is_some_and(|p| (p.first().copied().unwrap_or(0) < 20) == product))
            .max_by_key(|(v, _)| ver_parts(v))
            .map(|(v, _)| v.clone())
    };
    best(true, false).or_else(|| best(true, true)).or_else(|| best(false, false)).or_else(|| best(false, true))
}

pub async fn login(t: &Target, http: &reqwest::Client, log: Arc<Log>) -> Result<Client> {
    let mut c = Client::new(http, t, log);
    let r = http.get(format!("{}/api/versions", c.base)).header("Accept", "application/*+xml").send().await.map_err(|e| anyhow!("cannot reach VCF Automation: {}", c.explain(&e)))?;
    let st = r.status();
    let body = r.text().await.unwrap_or_default();
    if !st.is_success() {
        bail!("{}/api/versions answered HTTP {st}: this does not look like VCF Automation", c.base);
    }
    let list = crate::vcd::parse_versions(&body);
    let version = pick_version(&list).unwrap_or_else(|| "9.0.0".into());
    let user = if t.username.contains('@') { t.username.clone() } else { format!("{}@System", t.username) };
    let r = http
        .post(format!("{}/cloudapi/1.0.0/sessions/provider", c.base))
        .basic_auth(&user, Some(&t.password))
        .header("Accept", format!("application/json;version={version}"))
        .send()
        .await
        .map_err(|e| anyhow!("cannot reach VCF Automation: {}", c.explain(&e)))?;
    let st = r.status().as_u16();
    let token = r.headers().get("x-vmware-vcloud-access-token").and_then(|h| h.to_str().ok()).map(String::from);
    let session: Value = r.json().await.unwrap_or(Value::Null);
    match st {
        200..=299 => {}
        401 => bail!("login failed for {user}: wrong user name or password, or not a provider account (provider accounts sign in as name@System)"),
        403 => bail!("login refused for {user}: the account may not open a provider session (use an account of the System organization)"),
        _ => bail!("login failed for {user}: HTTP {st} {}", text(session.get("message"))),
    }
    let token = token.ok_or_else(|| anyhow!("login answered without an access token"))?;
    c.user = user;
    c.header("Authorization", format!("Bearer {token}"));
    c.accept(&format!("application/json;version={version}"), Some(&format!("application/*+json;version={version}")));
    c.on_logout(reqwest::Method::DELETE, "/cloudapi/1.0.0/sessions/current");
    let cells = c.list("cells", "/cloudapi/1.0.0/cells", Paging::Pages).await.unwrap_or_default();
    let product = cells.iter().map(|x| first(x, &["productVersion", "version"])).filter(|s| !s.is_empty()).max().unwrap_or_default();
    c.version = if product.is_empty() { format!("API {version}") } else { format!("{product} (API {version})") };
    c.info = json!({"session": session, "api": version, "cells": cells});
    Ok(c)
}

pub async fn check(c: &Client) -> String {
    let o = super::count_of(c, "organizations", "/cloudapi/1.0.0/orgs?page=1&pageSize=1", Paging::Pages).await;
    let r = super::count_of(c, "regions", "/cloudapi/v1/regions?page=1&pageSize=1", Paging::Pages).await;
    format!("{o}, {r}")
}

pub async fn fetch(c: &Client) -> Data {
    let mut d = Data::default();
    d.set_list("cells", arr(&c.info, "cells").into_iter().cloned().collect());
    for (k, what, path) in [
        ("orgs", "organizations", "/cloudapi/1.0.0/orgs"),
        ("regions", "regions", "/cloudapi/v1/regions"),
        ("zones", "zones", "/cloudapi/v1/zones"),
        ("supervisors", "Supervisors", "/cloudapi/v1/supervisors"),
        ("quotas", "region quotas", "/cloudapi/v1/virtualDatacenters"),
        ("storage_policies", "region storage policies", "/cloudapi/v1/regionStoragePolicies"),
        ("storage_classes", "storage classes", "/cloudapi/v1/storageClasses"),
        ("vm_classes", "VM classes", "/cloudapi/v1/virtualMachineClasses"),
        ("provider_gateways", "provider gateways", "/cloudapi/v1/providerGateways"),
        ("ip_spaces", "IP spaces", "/cloudapi/v1/ipSpaces"),
        ("edge_clusters", "edge clusters", "/cloudapi/v1/edgeClusters"),
        ("content_libraries", "content libraries", "/cloudapi/v1/contentLibraries"),
        ("vcenters", "vCenters", "/cloudapi/1.0.0/virtualCenters"),
        ("nsx_managers", "NSX Managers", "/cloudapi/v1/nsxManagers"),
        ("ldap", "organization LDAP settings", "/cloudapi/v1/orgSettings/ldap"),
    ] {
        if let Some(v) = c.list(what, path, Paging::Pages).await {
            d.set_list(k, v);
        }
    }
    let quota_tag = |p: &Value, it: &mut Value| {
        it["_quota"] = json!(text(p.get("name")));
        it["_quotaId"] = json!(text(p.get("id")));
        it["_org"] = json!(text(at(p, "org.name")));
    };
    let ns = c.each("namespaces", d.list("quotas"), Paging::Pages, |p| Some(format!("/cloudapi/v1/virtualDatacenters/{}/namespaces", text(p.get("id")))), quota_tag).await;
    d.set_list("namespaces", ns);
    let qvm = c.each("region quota VM classes", d.list("quotas"), Paging::Pages, |p| Some(format!("/cloudapi/v1/virtualDatacenters/{}/virtualMachineClasses", text(p.get("id")))), quota_tag).await;
    d.set_list("quota_vm_classes", qvm);
    // tenant identity providers (OIDC) per organization, legacy API
    let tenants: Vec<Value> = d.list("orgs").iter().filter(|o| !text(o.get("name")).eq_ignore_ascii_case("System")).cloned().collect();
    let mut tenants = tenants;
    c.each_value("organization OIDC settings", &mut tenants, |o| Some(format!("/api/admin/org/{}/settings/oauth", crate::vcd::uuid_of(&text(o.get("id"))))), "_oidc").await;
    // organizations with an OIDC provider set up (enabled, or at least named)
    d.set_list("org_oidc", tenants.into_iter().filter(|o| crate::jsheet::boolean(at(o, "_oidc.enabled")) == Some(true) || !first(o, &["_oidc.providerName", "_oidc.issuerId"]).is_empty()).collect());
    d
}

pub fn counts(d: &Data) -> Vec<(&'static str, usize)> {
    vec![("organizations", d.list("orgs").len()), ("regions", d.list("regions").len()), ("region quotas", d.list("quotas").len()), ("provider gateways", d.list("provider_gateways").len()), ("IP spaces", d.list("ip_spaces").len())]
}

fn identity_of(d: &Data, org: &Value) -> String {
    let id = text(org.get("id"));
    let name = text(org.get("name"));
    let mut out = Vec::new();
    if d.list("ldap").iter().any(|l| (text(at(l, "org.id")) == id || text(at(l, "orgRef.id")) == id || text(at(l, "org.name")) == name) && !first(l, &["ldapMode", "mode"]).eq_ignore_ascii_case("NONE")) {
        out.push("LDAP".to_string());
    }
    if let Some(o) = d.list("org_oidc").iter().find(|o| text(o.get("id")) == id)
        && crate::jsheet::boolean(at(o, "_oidc.enabled")) == Some(true)
    {
        out.push("OIDC".to_string());
    }
    out.join(", ")
}

pub fn sheets(d: &Data, ctx: &Ctx) -> Vec<Built> {
    let mut out = Vec::new();
    let site = json!({
        "version": ctx.version, "cells": d.list("cells").len(), "orgs": d.list("orgs").len(),
        "allApps": d.list("orgs").iter().filter(|o| crate::jsheet::boolean(o.get("isClassicTenant")) == Some(false)).count(),
        "vmApps": d.list("orgs").iter().filter(|o| crate::jsheet::boolean(o.get("isClassicTenant")) == Some(true)).count(),
        "regions": d.list("regions").len(), "zones": d.list("zones").len(), "supervisors": d.list("supervisors").len(),
        "quotas": d.list("quotas").len(), "namespaces": d.list("namespaces").len(), "gateways": d.list("provider_gateways").len(),
        "ipSpaces": d.list("ip_spaces").len(), "libraries": d.list("content_libraries").len(), "vcenters": d.list("vcenters").len(), "nsx": d.list("nsx_managers").len(),
    });
    out.push(ctx.sheet_ordered("vcfaSite", &[site], |r, v| {
        r.s("VCF Automation version", v, "version");
        r.i("Cells", v, "cells");
        r.i("Organizations", v, "orgs");
        r.i("All Apps organizations", v, "allApps");
        r.i("VM Apps organizations", v, "vmApps");
        r.i("Regions", v, "regions");
        r.i("Zones", v, "zones");
        r.i("Supervisors", v, "supervisors");
        r.i("Region quotas", v, "quotas");
        r.i("Namespaces", v, "namespaces");
        r.i("Provider gateways", v, "gateways");
        r.i("IP spaces", v, "ipSpaces");
        r.i("Content libraries", v, "libraries");
        r.i("vCenters", v, "vcenters");
        r.i("NSX Managers", v, "nsx");
    }));

    out.push(ctx.sheet("vcfaOrg", d.list("orgs"), |r, v| {
        r.s("Organization", v, "name");
        r.s("Display name", v, "displayName");
        r.t("Type", match crate::jsheet::boolean(v.get("isClassicTenant")) {
            Some(true) => "VM Apps".to_string(),
            Some(false) if text(v.get("name")).eq_ignore_ascii_case("System") => "Provider".to_string(),
            Some(false) => "All Apps".to_string(),
            None => String::new(),
        });
        r.b("Enabled", v, "isEnabled");
        r.b("Provider consumption org", v, "isProviderConsumptionOrg");
        r.b("Can manage organizations", v, "canManageOrgs");
        r.s("Managed by", v, "managedBy.name");
        r.n("Region quotas", if v.is_null() { None } else { Some(d.list("quotas").iter().filter(|q| text(at(q, "org.id")) == text(v.get("id"))).count() as i64) });
        r.t("Identity provider", if v.is_null() { String::new() } else { identity_of(d, v) });
        r.s("Status", v, "creationStatus");
        r.s("ID", v, "id");
    }));

    out.push(ctx.sheet("vcfaRegion", d.list("regions"), |r, v| {
        r.s("Region", v, "name");
        r.s("NSX Manager", v, "nsxManager.name");
        r.t("Supervisors", join(v, "supervisors", |s| text(s.get("name"))));
        r.s("Storage policies", v, "storagePolicies");
        r.i("CPU capacity (MHz)", v, "cpuCapacityMHz");
        r.i("CPU reservation capacity (MHz)", v, "cpuReservationCapacityMHz");
        r.i("Memory capacity (MiB)", v, "memoryCapacityMiB");
        r.i("Memory reservation capacity (MiB)", v, "memoryReservationCapacityMiB");
        r.s("Load balancer", v, "loadBalancerType");
        r.s("Status", v, "status");
        r.s("Description", v, "description");
    }));

    out.push(ctx.sheet("vcfaZone", d.list("zones"), |r, v| {
        r.s("Zone", v, "name");
        r.t("Region", first(v, &["region.name", "regionRef.name"]));
        r.t("Supervisor", first(v, &["supervisor.name", "supervisorRef.name"]));
        r.t("CPU capacity (MHz)", first(v, &["cpuCapacityMHz", "totalCPUCapacityMHz"]));
        r.t("Memory capacity (MiB)", first(v, &["memoryCapacityMiB", "totalMemoryCapacityMiB"]));
        r.s("Status", v, "status");
    }));

    out.push(ctx.sheet("vcfaSupervisor", d.list("supervisors"), |r, v| {
        r.s("Supervisor", v, "name");
        r.s("Region", v, "region.name");
        r.s("vCenter", v, "virtualCenter.name");
        r.s("NSX Manager", v, "nsxManager.name");
        r.s("Load balancer", v, "loadBalancerType");
        r.b("Dedicated to VM Apps", v, "isDedicatedForClassicTenants");
        r.s("Supervisor ID", v, "supervisorId");
    }));

    let mut quota_rows = Vec::new();
    for q in d.list("quotas") {
        let zs = arr(q, "zoneResourceAllocation");
        if zs.is_empty() {
            quota_rows.push(q.clone());
        }
        for z in zs {
            let mut x = q.clone();
            x["_zone"] = z.clone();
            quota_rows.push(x);
        }
    }
    out.push(ctx.sheet("vcfaRegionQuota", &quota_rows, |r, v| {
        r.s("Organization", v, "org.name");
        r.s("Region quota", v, "name");
        r.s("Region", v, "region.name");
        r.s("Zone", v, "_zone.zone.name");
        r.i("CPU limit (MHz)", v, "_zone.resourceAllocation.cpuLimitMHz");
        r.i("CPU reservation (MHz)", v, "_zone.resourceAllocation.cpuReservationMHz");
        r.i("Memory limit (MiB)", v, "_zone.resourceAllocation.memoryLimitMiB");
        r.i("Memory reservation (MiB)", v, "_zone.resourceAllocation.memoryReservationMiB");
        r.t("Supervisors", join(v, "supervisors", |s| text(s.get("name"))));
        r.t("VM classes", join_texts(d.list("quota_vm_classes").iter().filter(|c| !v.is_null() && text(c.get("_quotaId")) == text(v.get("id"))).map(|c| text(c.get("name")))));
        r.b("Full allocation", v, "isFullAllocation");
        r.s("Status", v, "status");
    }));

    out.push(ctx.sheet("vcfaNamespace", d.list("namespaces"), |r, v| {
        r.s("Organization", v, "_org");
        r.s("Region quota", v, "_quota");
        r.s("Namespace", v, "name");
        r.t("Project", first(v, &["project.name", "projectRef.name"]));
        r.t("Zone", first(v, &["zone.name", "zones"]));
        r.t("Class", first(v, &["namespaceClass.name", "className"]));
        r.t("Status", first(v, &["status", "phase"]));
    }));

    out.push(ctx.sheet("vcfaStoragePolicy", d.list("storage_policies"), |r, v| {
        r.s("Storage policy", v, "name");
        r.t("Region", first(v, &["region.name", "regionRef.name"]));
        r.t("Capacity (MB)", first(v, &["storageCapacityMB", "storageCapacityMiB"]));
        r.t("Consumed (MB)", first(v, &["storageConsumedMB", "storageConsumedMiB"]));
        r.s("Status", v, "status");
    }));

    out.push(ctx.sheet("vcfaStorageClass", d.list("storage_classes"), |r, v| {
        r.s("Storage class", v, "name");
        r.t("Region", first(v, &["region.name", "regionRef.name"]));
        r.t("Storage policy", first(v, &["storagePolicy.name", "regionStoragePolicy.name"]));
        r.t("Capacity (MiB)", first(v, &["storageCapacityMiB", "storageCapacityMB"]));
        r.t("Consumed (MiB)", first(v, &["storageConsumedMiB", "storageConsumedMB"]));
        r.t("Zones", join(v, "zones", |z| text(z.get("name"))));
    }));

    out.push(ctx.sheet("vcfaVmClass", d.list("vm_classes"), |r, v| {
        r.s("VM class", v, "name");
        r.t("Region", first(v, &["region.name", "regionRef.name"]));
        r.t("vCPUs", first(v, &["cpuCount", "cpus", "numCPUs"]));
        r.t("Memory (MiB)", first(v, &["memoryMiB", "memoryMB"]));
        r.t("CPU reservation", first(v, &["cpuReservationRequestedMHz", "cpuReservation"]));
        r.t("Memory reservation", first(v, &["memoryReservationRequestedMiB", "memoryReservation"]));
        r.t("Reserved", first(v, &["reserved", "isReserved"]));
    }));

    out.push(ctx.sheet("vcfaProviderGateway", d.list("provider_gateways"), |r, v| {
        r.s("Provider gateway", v, "name");
        r.s("Organization", v, "orgRef.name");
        r.s("Region", v, "regionRef.name");
        r.s("Backing type", v, "backingType");
        r.s("Backing", v, "backingRef.name");
        r.t("IP spaces", join(v, "ipSpaceRefs", |x| text(x.get("name"))));
        r.s("Inbound remote networks", v, "inboundRemoteNetworks");
        r.b("Advertise private IP blocks", v, "allowAdvertisingPrivateIpBlocks");
        r.b("Outbound SNAT", v, "natConfig.enableSnat");
        r.s("SNAT IP space", v, "natConfig.ipSpaceRef.name");
        r.s("Status", v, "status");
    }));

    out.push(ctx.sheet("vcfaIpSpace", d.list("ip_spaces"), |r, v| {
        r.s("IP space", v, "name");
        r.s("Region", v, "regionRef.name");
        r.t("Internal scope", join(v, "internalScopeCidrBlocks", |b| text(b.get("cidr"))));
        r.s("External scope", v, "externalScopeCidr");
        r.t("IP ranges", join(v, "ipAddressRanges", |x| format!("{}-{}", text(x.get("startIpAddress")), text(x.get("endIpAddress")))));
        r.t("Reserved ranges", join(v, "reservedIpAddressRanges", |x| format!("{}-{}", text(x.get("startIpAddress")), text(x.get("endIpAddress")))));
        r.i("Default quota: IPs", v, "defaultQuota.maxIpCount");
        r.i("Default quota: CIDRs", v, "defaultQuota.maxCidrCount");
        r.i("Default quota: max subnet size", v, "defaultQuota.maxSubnetSize");
        r.b("Subnet exclusive", v, "subnetExclusive");
        r.b("Provider visibility only", v, "providerVisibilityOnly");
        r.b("Imported IP block", v, "isImportedIpBlock");
        r.s("Distributed VLAN connection", v, "dedicatedDistributedVlanConnectionRef.name");
        r.s("Status", v, "status");
    }));

    out.push(ctx.sheet("vcfaEdgeCluster", d.list("edge_clusters"), |r, v| {
        r.s("Edge cluster", v, "name");
        r.t("Region", first(v, &["regionRef.name", "region.name"]));
        r.t("NSX Manager", first(v, &["nsxManagerRef.name", "nsxManager.name"]));
        r.t("Edge nodes", first(v, &["nodeCount", "edgeNodeCount"]));
        r.t("Deployment type", first(v, &["deploymentType"]));
        r.t("Health", first(v, &["healthStatus", "status"]));
    }));

    out.push(ctx.sheet("vcfaContentLibrary", d.list("content_libraries"), |r, v| {
        r.s("Content library", v, "name");
        r.s("Organization", v, "org.name");
        r.s("Type", v, "libraryType");
        r.b("Subscribed", v, "isSubscribed");
        r.b("Shared", v, "isShared");
        r.b("Project scoped", v, "isProjectScoped");
        r.t("Storage classes", join(v, "storageClasses", |x| format!("{} ({})", text(x.get("name")), text(at(x, "region.name")))));
        r.s("Subscription URL", v, "subscriptionConfig.subscriptionUrl");
        r.d("Created", v, "creationDate");
        r.s("Status", v, "status");
    }));

    out.push(ctx.sheet("vcfaVcenter", d.list("vcenters"), |r, v| {
        r.s("vCenter", v, "name");
        r.s("URL", v, "url");
        r.t("Version", first(v, &["vcVersion", "version"]));
        r.b("Enabled", v, "isEnabled");
        r.b("Connected", v, "isConnected");
        r.t("Status", first(v, &["status", "listenerState"]));
        r.s("Mode", v, "mode");
    }));

    out.push(ctx.sheet("vcfaNsxManager", d.list("nsx_managers"), |r, v| {
        r.s("NSX Manager", v, "name");
        r.s("URL", v, "url");
        r.t("Version", first(v, &["version", "productVersion"]));
        r.t("Status", first(v, &["status", "connectionStatus"]));
    }));

    let mut idp = Vec::new();
    for l in d.list("ldap") {
        idp.push(json!({"org": first(l, &["org.name", "orgRef.name"]), "type": "LDAP", "mode": first(l, &["ldapMode", "mode"]), "detail": first(l, &["customOrgLdapSettings.hostName", "hostName", "customOrgLdapSettings.searchBase"]), "enabled": Value::Null}));
    }
    for o in d.list("org_oidc") {
        let s = &o["_oidc"];
        idp.push(json!({"org": text(o.get("name")), "type": "OIDC", "mode": first(s, &["providerName", "name"]), "detail": first(s, &["issuerId", "wellKnownEndpoint", "userInfoEndpoint"]), "enabled": at(s, "enabled")}));
    }
    out.push(ctx.sheet("vcfaIdentityProvider", &idp, |r, v| {
        r.s("Organization", v, "org");
        r.s("Type", v, "type");
        r.s("Mode / provider", v, "mode");
        r.s("Endpoint", v, "detail");
        r.b("Enabled", v, "enabled");
    }));
    out
}

pub fn health(d: &Data, _ctx: &Ctx) -> Vec<Value> {
    let mut h = Vec::new();
    let ok = |s: &str| s.is_empty() || matches!(s.to_ascii_uppercase().as_str(), "READY" | "REALIZED" | "ACTIVE" | "NORMAL" | "CONNECTED" | "UP" | "SUCCESS" | "CREATED" | "GREEN");
    for (list, kind, key) in [("regions", "Region", "status"), ("supervisors", "Supervisor", "status"), ("quotas", "Region quota", "status"), ("provider_gateways", "Provider gateway", "status"), ("ip_spaces", "IP space", "status"), ("content_libraries", "Content library", "status")] {
        for x in d.list(list) {
            let s = text(x.get(key));
            if !ok(&s) {
                h.push(finding(text(x.get("name")), kind, "Warning", format!("status {s}")));
            }
        }
    }
    for v in d.list("vcenters") {
        if crate::jsheet::boolean(v.get("isConnected")) == Some(false) {
            h.push(finding(text(v.get("name")), "vCenter", "Critical", "VCF Automation is not connected to this vCenter"));
        }
    }
    for q in d.list("quotas") {
        if arr(q, "zoneResourceAllocation").iter().all(|z| crate::jsheet::int(at(z, "resourceAllocation.cpuLimitMHz")).unwrap_or(0) == 0 && crate::jsheet::int(at(z, "resourceAllocation.memoryLimitMiB")).unwrap_or(0) == 0)
            && !arr(q, "zoneResourceAllocation").is_empty()
        {
            h.push(finding(text(q.get("name")), "Region quota", "Info", format!("no CPU or memory limit set ({})", text(at(q, "org.name")))));
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_choice() {
        let l = |v: &[(&str, bool)]| v.iter().map(|(a, b)| (a.to_string(), *b)).collect::<Vec<_>>();
        assert_eq!(pick_version(&l(&[("40.0", false), ("9.0.0", false), ("9.1.0", false), ("10.0.0.0-alpha", false)])).as_deref(), Some("9.1.0"));
        assert_eq!(pick_version(&l(&[("39.0", false), ("40.0", false)])).as_deref(), Some("40.0"));
        assert_eq!(pick_version(&l(&[])), None);
    }
}
