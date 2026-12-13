//! VCF Protection and Recovery (`collect --source recovery`; Site Recovery Manager / VMware Live
//! Site Recovery and vSphere Replication REST API gateways, `/api/rest/srm/v2` and
//! `/api/rest/vr/v2`): the server, its pairings, protection groups and their VMs, recovery
//! plans, inventory mappings, placeholder datastores, array managers and replications.
//!
//! Sign-in: `POST .../session` with basic credentials (an SSO account of the local vCenter);
//! the same credentials open the remote-site session each pairing needs for its protection
//! groups, plans and replications.

use super::{finding, join_texts, Client, Ctx, Data, Paging};
use crate::input::Target;
use crate::jsheet::{at, boolean, first, int, text, Built};
use crate::log::Log;
use crate::vcd::Got;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::sync::Arc;

pub const TEMPLATE: &str = "fqdn,ip,username,password,port\n\
# collect with --source recovery; the Protection and Recovery (Site Recovery Manager / vSphere Replication) appliance of each site, an SSO account\n\
dr-site-a.example.local,10.0.0.80,svc-veat@vsphere.local,ChangeMe!\n";

const SRM: &str = "/api/rest/srm/v2";
const VR: &str = "/api/rest/vr/v2";

/// Opens a session on one REST gateway; None when the gateway is not there.
async fn session(http: &reqwest::Client, base: &str, api: &str, t: &Target) -> Result<Option<String>> {
    let r = http.post(format!("{base}{api}/session")).basic_auth(&t.username, Some(&t.password)).header("Accept", "application/json").send().await?;
    let st = r.status().as_u16();
    let body: Value = r.json().await.unwrap_or(Value::Null);
    match st {
        200..=299 => Ok(Some(text(body.get("session_id"))).filter(|s| !s.is_empty())),
        401 | 403 => bail!("login failed for {}: wrong user name or password, or the account may not use {api} ({})", t.username, text(body.get("message"))),
        _ => Ok(None),
    }
}

pub async fn login(t: &Target, http: &reqwest::Client, log: Arc<Log>) -> Result<Client> {
    let mut c = Client::new(http, t, log);
    let srm = session(http, &c.base, SRM, t).await.map_err(|e| match e.downcast_ref::<reqwest::Error>() {
        Some(h) => anyhow!("cannot reach the appliance: {}", c.explain(h)),
        None => e,
    })?;
    let vr = session(http, &c.base, VR, t).await.unwrap_or(None);
    if srm.is_none() && vr.is_none() {
        bail!("{} answers neither {SRM}/session nor {VR}/session: this does not look like a VCF Protection and Recovery (Site Recovery Manager or vSphere Replication) appliance", c.base);
    }
    if let Some(s) = &srm {
        c.header_for(SRM, "x-dr-session", s.clone());
        c.on_logout(reqwest::Method::DELETE, &format!("{SRM}/session"));
    }
    if let Some(s) = &vr {
        c.header_for(VR, "x-dr-session", s.clone());
        c.on_logout(reqwest::Method::DELETE, &format!("{VR}/session"));
    }
    let info = if srm.is_some() { c.value("server info", &format!("{SRM}/server/info")).await.unwrap_or(Value::Null) } else { Value::Null };
    c.version = match (text(info.get("version")), text(info.get("build_number"))) {
        (v, _) if v.is_empty() => String::new(),
        (v, b) if b.is_empty() => v,
        (v, b) => format!("{v} build {b}"),
    };
    c.info = json!({"srm": srm.is_some(), "vr": vr.is_some(), "server": info});
    Ok(c)
}

pub async fn check(c: &Client) -> String {
    let mut parts = Vec::new();
    if boolean(c.info.get("srm")) == Some(true) {
        parts.push(format!("Site Recovery: {}", super::count_of(c, "pairings", &format!("{SRM}/pairings"), Paging::Offset).await));
    }
    if boolean(c.info.get("vr")) == Some(true) {
        parts.push(format!("Replication: {}", super::count_of(c, "pairings", &format!("{VR}/pairings"), Paging::Offset).await));
    }
    parts.join(", ")
}

async fn remote(c: &Client, t: &Target, api: &str, pid: &str) -> bool {
    match c.send_as(reqwest::Method::POST, &format!("{api}/pairings/{pid}/remote-session"), None, Some((&t.username, &t.password))).await {
        Got::Ok(_) => true,
        Got::Denied(st) => {
            c.log.warn(format!("remote-site sign-in refused for pairing {pid} (HTTP {st}): its protection groups, plans and replications may be missing"));
            false
        }
        _ => false,
    }
}

fn pairing_tag(p: &Value) -> Value {
    json!({
        "id": text(p.get("pairing_id")),
        "local": first(p, &["local_srm_server.name", "local_vrms.name", "local_vrms_server.name", "local_vc_server.name"]),
        "remote": first(p, &["remote_srm_server.name", "remote_vrms.name", "remote_vrms_server.name", "remote_vc_server.name"]),
    })
}

pub async fn fetch(c: &Client, t: &Target) -> Data {
    let mut d = Data::default();
    d.set_obj("server", c.info.get("server").cloned().unwrap_or(Value::Null));
    if boolean(c.info.get("srm")) == Some(true) {
        let mut pairings = c.list("pairings", &format!("{SRM}/pairings"), Paging::Offset).await.unwrap_or_default();
        for p in pairings.iter_mut() {
            let pid = text(p.get("pairing_id"));
            p["_remote"] = json!(remote(c, t, SRM, &pid).await);
        }
        let tag = |p: &Value, it: &mut Value| it["_pairing"] = pairing_tag(p);
        let groups = c.each("protection groups", &pairings, Paging::Offset, |p| Some(format!("{SRM}/pairings/{}/protection-management/groups", text(p.get("pairing_id")))), tag).await;
        let gvms = c
            .each("protected VMs", &groups, Paging::Offset, |g| Some(format!("{SRM}/pairings/{}/protection-management/groups/{}/vms", text(at(g, "_pairing.id")), text(g.get("id")))), |g, it| {
                it["_pairing"] = g["_pairing"].clone();
                it["_group"] = json!(text(g.get("name")));
            })
            .await;
        let plans = c.each("recovery plans", &pairings, Paging::Offset, |p| Some(format!("{SRM}/pairings/{}/recovery-management/plans", text(p.get("pairing_id")))), tag).await;
        let plan_groups = c
            .each("recovery plan protection groups", &plans, Paging::Offset, |pl| Some(format!("{SRM}/pairings/{}/recovery-management/plans/{}/protection-groups", text(at(pl, "_pairing.id")), text(pl.get("id")))), |pl, it| it["_plan"] = json!(text(pl.get("id"))))
            .await;
        // mappings of both SRM servers of each pairing
        let mut srms = Vec::new();
        for p in &pairings {
            for side in ["local_srm_server", "remote_srm_server"] {
                let id = text(at(p, &format!("{side}.id")));
                if !id.is_empty() {
                    srms.push(json!({"pid": text(p.get("pairing_id")), "srm": id, "site": text(at(p, &format!("{side}.name"))), "_pairing": pairing_tag(p)}));
                }
            }
        }
        let mut maps = Vec::new();
        for (kind, seg) in [("Folder", "folders"), ("Network", "networks"), ("Resource", "resources"), ("Storage policy", "storage-policies"), ("Test network", "test-networks"), ("Placeholder datastore", "placeholder-datastores")] {
            maps.extend(
                c.each(&format!("{} mappings", kind.to_lowercase()), &srms, Paging::Offset, |s| Some(format!("{SRM}/pairings/{}/srms/{}/inventory-mappings/{seg}", text(s.get("pid")), text(s.get("srm")))), |s, it| {
                    it["_site"] = json!(text(s.get("site")));
                    it["_kind"] = json!(kind);
                })
                .await,
            );
        }
        let arrays = c.each("array managers", &srms, Paging::Offset, |s| Some(format!("{SRM}/pairings/{}/srms/{}/replication-management/abr/array-managers", text(s.get("pid")), text(s.get("srm")))), |s, it| it["_site"] = json!(text(s.get("site")))).await;
        d.set_list("pairings", pairings);
        d.set_list("groups", groups);
        d.set_list("group_vms", gvms);
        d.set_list("plans", plans);
        d.set_list("plan_groups", plan_groups);
        d.set_list("mappings", maps);
        d.set_list("array_managers", arrays);
    }
    if boolean(c.info.get("vr")) == Some(true) {
        let mut vp = c.list("replication pairings", &format!("{VR}/pairings"), Paging::Offset).await.unwrap_or_default();
        for p in vp.iter_mut() {
            let pid = text(p.get("pairing_id"));
            p["_remote"] = json!(remote(c, t, VR, &pid).await);
            p["_kind"] = json!("vSphere Replication");
        }
        let reps = c.each("replications", &vp, Paging::Offset, |p| Some(format!("{VR}/pairings/{}/replications", text(p.get("pairing_id")))), |p, it| it["_pairing"] = pairing_tag(p)).await;
        d.set_list("vr_pairings", vp);
        d.set_list("replications", reps);
    }
    d
}

pub fn counts(d: &Data) -> Vec<(&'static str, usize)> {
    vec![("pairings", d.list("pairings").len() + d.list("vr_pairings").len()), ("protection groups", d.list("groups").len()), ("recovery plans", d.list("plans").len()), ("protected VMs", d.list("group_vms").len()), ("replications", d.list("replications").len())]
}

/// (protected side, recovery side) of a mapping: the names under keys that start with
/// protected/primary/source and recovery/secondary/target.
fn sides(v: &Value) -> (String, String) {
    let Some(m) = v.as_object() else { return (String::new(), String::new()) };
    let mut a = String::new();
    let mut b = String::new();
    for (k, x) in m {
        if k.starts_with('_') {
            continue;
        }
        let l = k.to_ascii_lowercase();
        let name = match x {
            Value::Object(_) => first(x, &["name", "id"]),
            _ => text(Some(x)),
        };
        if a.is_empty() && (l.starts_with("protected") || l.starts_with("primary") || l.starts_with("source")) {
            a = name;
        } else if b.is_empty() && (l.starts_with("recovery") || l.starts_with("secondary") || l.starts_with("target")) {
            b = name;
        }
    }
    if a.is_empty() && b.is_empty() {
        b = first(v, &["name", "datastore.name", "id"]);
    }
    (a, b)
}

fn ok_status(s: &str) -> bool {
    s.is_empty() || matches!(s.to_ascii_uppercase().as_str(), "OK" | "CONNECTED" | "READY" | "GREEN" | "PROTECTED" | "SHADOWING" | "OK_STATUS" | "NOT_RUNNING" | "COMPLETE")
}

pub fn sheets(d: &Data, ctx: &Ctx) -> Vec<Built> {
    let mut out = Vec::new();
    let s = d.obj("server");
    let vr_version = d.list("vr_pairings").first().map(|p| first(p, &["local_vrms.version", "local_vrms_server.version"])).unwrap_or_default();
    let site = json!({
        "name": text(s.get("name")), "version": text(s.get("version")), "build": text(s.get("build_number")), "status": text(s.get("server_status")),
        "vc": text(s.get("vc_name")), "vr": vr_version, "pairings": d.list("pairings").len(), "vrPairings": d.list("vr_pairings").len(),
        "groups": d.list("groups").len(), "plans": d.list("plans").len(), "vms": d.list("group_vms").len(), "reps": d.list("replications").len(),
    });
    out.push(ctx.sheet_ordered("drSite", &[site], |r, v| {
        r.s("Site Recovery server", v, "name");
        r.s("Site Recovery version", v, "version");
        r.s("Build", v, "build");
        r.s("Server status", v, "status");
        r.s("vCenter", v, "vc");
        r.s("vSphere Replication version", v, "vr");
        r.i("Site Recovery pairings", v, "pairings");
        r.i("Replication pairings", v, "vrPairings");
        r.i("Protection groups", v, "groups");
        r.i("Recovery plans", v, "plans");
        r.i("Protected VMs", v, "vms");
        r.i("Replications", v, "reps");
    }));

    let pairs: Vec<Value> = d.list("pairings").iter().map(|p| { let mut p = p.clone(); p["_kind"] = json!("Site Recovery"); p }).chain(d.list("vr_pairings").iter().cloned()).collect();
    out.push(ctx.sheet("drPairing", &pairs, |r, v| {
        r.s("Kind", v, "_kind");
        r.t("Local server", first(v, &["local_srm_server.name", "local_vrms.name", "local_vrms_server.name"]));
        r.t("Local vCenter", first(v, &["local_vc_server.name"]));
        r.t("Remote server", first(v, &["remote_srm_server.name", "remote_vrms.name", "remote_vrms_server.name"]));
        r.t("Remote vCenter", first(v, &["remote_vc_server.name"]));
        r.t("Remote version", first(v, &["remote_srm_server.version", "remote_vrms.version", "remote_vrms_server.version"]));
        r.t("Remote status", first(v, &["remote_srm_server.server_status", "remote_vrms.server_status", "remote_vc_server.server_status"]));
        r.b("Remote session", v, "_remote");
        r.s("Pairing ID", v, "pairing_id");
    }));

    out.push(ctx.sheet("drProtectionGroup", d.list("groups"), |r, v| {
        r.s("Protection group", v, "name");
        r.s("Protected site", v, "protected_site_name");
        r.s("Recovery site", v, "recovery_site_name");
        r.s("Replication type", v, "replication_type");
        r.i("VMs", v, "total_vms");
        r.s("Status", v, "status");
        r.s("Recovery status", v, "recovery_status");
        r.s("Folder", v, "location_name");
        r.s("Array pair", v, "array_pair");
        r.s("Description", v, "description");
    }));

    out.push(ctx.sheet("drProtectedVm", d.list("group_vms"), |r, v| {
        r.s("Protection group", v, "_group");
        let n = first(v, &["name", "vm_name"]);
        r.t("VM", r.ctx.vm(&n));
        r.t("Protection status", first(v, &["protection_status", "status", "state"]));
        r.t("Recovery priority", first(v, &["recovery_priority", "priority"]));
        r.s("Remote site", v, "_pairing.remote");
    }));

    let groups_of = |plan: &Value| join_texts(d.list("plan_groups").iter().filter(|g| text(g.get("_plan")) == text(plan.get("id"))).map(|g| text(g.get("name"))));
    out.push(ctx.sheet("drRecoveryPlan", d.list("plans"), |r, v| {
        r.s("Recovery plan", v, "name");
        r.s("Protected site", v, "protected_site_name");
        r.s("Recovery site", v, "recovery_site_name");
        r.s("Status", v, "status");
        r.t("Protection groups", if v.is_null() { String::new() } else { groups_of(v) });
        r.b("Running", v, "is_running");
        r.b("Reprotect without recovery", v, "plan_rwr_enabled");
        r.s("Folder", v, "location_name");
        r.s("Description", v, "description");
    }));

    out.push(ctx.sheet("drMapping", d.list("mappings"), |r, v| {
        let (a, b) = sides(v);
        r.s("Site", v, "_site");
        r.s("Kind", v, "_kind");
        r.t("Protected site object", a);
        r.t("Recovery site object", b);
    }));

    out.push(ctx.sheet("drArrayManager", d.list("array_managers"), |r, v| {
        r.s("Site", v, "_site");
        r.t("Array manager", first(v, &["name", "id"]));
        r.t("Storage adapter", first(v, &["storage_adapter.name", "sra_name", "storage_adapter_id"]));
        r.t("Status", first(v, &["status", "state"]));
    }));

    out.push(ctx.sheet("drReplication", d.list("replications"), |r, v| {
        let n = first(v, &["name", "vm_name"]);
        r.t("VM", r.ctx.vm(&n));
        r.s("Source site", v, "source_site_name");
        r.s("Target site", v, "target_site_name");
        r.i("RPO (min)", v, "rpo");
        r.t("Status", first(v, &["status.status", "status"]));
        r.b("RPO violation", v, "status.rpo_violation");
        r.s("Type", v, "type");
        r.b("Enhanced replication", v, "enhanced_replication");
        r.b("Point-in-time instances", v, "mpit_enabled");
        r.i("Instances kept", v, "mpit_instances");
        r.i("Days kept", v, "mpit_days");
        r.b("Quiescing", v, "quiescing_enabled");
        r.b("Network compression", v, "network_compression_enabled");
        r.b("Encryption", v, "encryption_enabled");
        r.d("Last sync", v, "last_sync_time");
        r.i("Last sync duration (s)", v, "last_sync_duration");
        r.i("Last sync size (bytes)", v, "last_sync_size");
        r.s("Replication server", v, "replication_server_name");
        r.s("Recovery solution", v, "recovery_solution");
    }));
    out
}

pub fn health(d: &Data, ctx: &Ctx) -> Vec<Value> {
    let mut h = Vec::new();
    let st = text(d.obj("server").get("server_status"));
    if !ok_status(&st) {
        h.push(finding(ctx.server.clone(), "Site Recovery server", "Critical", format!("server status {st}")));
    }
    for p in d.list("pairings").iter().chain(d.list("vr_pairings")) {
        let remote = first(p, &["remote_srm_server.name", "remote_vrms.name", "remote_vrms_server.name"]);
        let rs = first(p, &["remote_srm_server.server_status", "remote_vrms.server_status"]);
        if !ok_status(&rs) {
            h.push(finding(remote.clone(), "Pairing", "Critical", format!("remote server status {rs}")));
        }
        if boolean(p.get("_remote")) == Some(false) {
            h.push(finding(remote, "Pairing", "Warning", "the remote-site sign-in failed with the same credentials: protection groups, plans and replications of this pairing may be incomplete"));
        }
    }
    for g in d.list("groups") {
        let s = text(g.get("status"));
        if !ok_status(&s) {
            h.push(finding(text(g.get("name")), "Protection group", "Warning", format!("status {s}")));
        }
    }
    for p in d.list("plans") {
        let s = text(p.get("status"));
        if !ok_status(&s) && !s.eq_ignore_ascii_case("RECOVERED") {
            h.push(finding(text(p.get("name")), "Recovery plan", "Warning", format!("status {s}")));
        }
    }
    for x in d.list("replications") {
        let name = ctx.vm(&first(x, &["name", "vm_name"]));
        let s = first(x, &["status.status", "status"]);
        if !ok_status(&s) {
            h.push(finding(name.clone(), "Replication", "Warning", format!("status {s} {}", text(at(x, "configuration_error.message"))).trim().to_string()));
        }
        if boolean(at(x, "status.rpo_violation")) == Some(true) || boolean(x.get("current_rpo_violation")) == Some(true) || int(x.get("current_rpo_violation")).unwrap_or(0) > 0 {
            h.push(finding(name, "Replication", "Warning", format!("RPO of {} min violated", text(x.get("rpo")))));
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapping_sides() {
        let v = json!({"id": "m1", "protected_folder": {"name": "Prod"}, "recovery_folder": {"name": "Prod-DR"}, "_site": "a"});
        assert_eq!(sides(&v), ("Prod".to_string(), "Prod-DR".to_string()));
        assert_eq!(sides(&json!({"datastore": {"name": "ph-ds"}})), (String::new(), "ph-ds".to_string()));
        assert!(ok_status("OK") && !ok_status("ERROR"));
    }
}
