//! Inventory model: everything except per-VM detail, gathered with a few bulk
//! PropertyCollector calls, plus the lookup helpers the tab builders share.

use crate::anon::Anon;
use crate::vim::{api_at_least, MoRef, ObjectContent, Vim};
use crate::xml::Node;
use anyhow::{Context, Result};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Debug)]
pub struct Ent {
    pub ty: String,
    pub name: String,
    pub parent: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Dc {
    pub vm_folder: String,
    pub host_folder: String,
}

/// Cheap per-VM facts fetched for every VM before the detailed pass.
#[derive(Clone, Debug, Default)]
pub struct VmIdx {
    pub id: String,
    pub name: String, // already anonymized when anonymization is on
    pub real_name: String,
    pub powered_on: bool,
    pub template: bool,
    pub host: Option<String>,
    pub num_cpu: i64,
    pub mem_mb: i64,
    pub guest_mem: i64,
    pub swapped: i64,
    pub ballooned: i64,
    pub vapp: Option<String>,
    pub datastores: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct CustomField {
    pub key: String,
    pub name: String,
    pub mo_type: String,
}

#[derive(Default)]
pub struct Inv {
    pub server: String,
    pub vc_uuid: String,
    pub api_version: String,
    pub full_name: String,
    pub ents: HashMap<String, Ent>,
    pub dcs: HashMap<String, Dc>,
    pub clusters: Vec<ObjectContent>,
    pub cluster_idx: HashMap<String, usize>,
    pub pools: Vec<ObjectContent>,
    pub networks: HashMap<String, String>, // id -> name
    pub dvpgs: Vec<ObjectContent>,
    pub dvpg_by_key: HashMap<String, usize>,
    pub dvs: Vec<ObjectContent>,
    pub dvs_by_uuid: HashMap<String, usize>,
    pub dvs_by_id: HashMap<String, usize>,
    pub datastores: Vec<ObjectContent>,
    pub ds_by_name: HashMap<String, usize>,
    pub pods: HashMap<String, ObjectContent>,
    pub fields: Vec<CustomField>,
    pub licenses: Vec<Node>,
    pub host_licenses: HashMap<String, Vec<String>>,
    pub vms: Vec<VmIdx>,
    pub vm_pos: HashMap<String, usize>,
    /// object id -> (category -> tag names)
    pub tags: HashMap<String, BTreeMap<String, Vec<String>>>,
    pub warnings: Vec<String>,
}

impl Inv {
    pub fn name(&self, id: &str) -> String {
        self.ents.get(id).map(|e| e.name.clone()).unwrap_or_default()
    }

    pub fn ty(&self, id: &str) -> &str {
        self.ents.get(id).map(|e| e.ty.as_str()).unwrap_or("")
    }

    /// First ancestor (or self) of a given type.
    pub fn ancestor(&self, id: &str, ty: &str) -> Option<String> {
        let mut cur = Some(id.to_string());
        let mut guard = 0;
        while let Some(c) = cur {
            guard += 1;
            if guard > 64 {
                return None;
            }
            let e = self.ents.get(&c)?;
            if e.ty == ty {
                return Some(c);
            }
            cur = e.parent.clone();
        }
        None
    }

    pub fn datacenter_name(&self, id: &str) -> String {
        self.ancestor(id, "Datacenter").map(|d| self.name(&d)).unwrap_or_default()
    }

    /// Path of names from the datacenter (exclusive) down to `id` (inclusive).
    fn path_below_dc(&self, id: &str) -> Option<(String, Vec<String>)> {
        let mut chain = Vec::new();
        let mut cur = Some(id.to_string());
        let mut guard = 0;
        while let Some(c) = cur {
            guard += 1;
            if guard > 64 {
                return None;
            }
            let e = self.ents.get(&c)?;
            if e.ty == "Datacenter" {
                chain.reverse();
                return Some((c, chain));
            }
            chain.push(c.clone());
            cur = e.parent.clone();
        }
        None
    }

    /// RVTools folder path of a VM folder: "/DC" for the datacenter's VM folder,
    /// "/DC/Sub/Folder" below it.
    pub fn folder_path(&self, folder_id: &str) -> String {
        let Some((dc, chain)) = self.path_below_dc(folder_id) else { return String::new() };
        let dcname = self.name(&dc);
        let vmf = self.dcs.get(&dc).map(|d| d.vm_folder.clone()).unwrap_or_default();
        let mut out = format!("/{dcname}");
        for id in chain {
            if id == vmf {
                continue;
            }
            out.push('/');
            out.push_str(&self.name(&id));
        }
        out
    }

    /// RVTools resource pool path: "/DC/Cluster/Resources/Pool" (the datacenter's host
    /// folder is left out; nested host folders are kept).
    pub fn pool_path(&self, pool_id: &str) -> String {
        let Some((dc, chain)) = self.path_below_dc(pool_id) else { return String::new() };
        let dcname = self.name(&dc);
        let hf = self.dcs.get(&dc).map(|d| d.host_folder.clone()).unwrap_or_default();
        let vmf = self.dcs.get(&dc).map(|d| d.vm_folder.clone()).unwrap_or_default();
        let mut out = format!("/{dcname}");
        for id in chain {
            if id == hf || id == vmf {
                continue;
            }
            out.push('/');
            out.push_str(&self.name(&id));
        }
        out
    }

    /// Cluster (ClusterComputeResource) containing a host, if any.
    pub fn host_cluster(&self, host_id: &str) -> Option<String> {
        let parent = self.ents.get(host_id)?.parent.clone()?;
        if self.ty(&parent) == "ClusterComputeResource" {
            Some(parent)
        } else {
            None
        }
    }

    pub fn cluster(&self, id: &str) -> Option<&ObjectContent> {
        self.cluster_idx.get(id).map(|i| &self.clusters[*i])
    }

    pub fn vm(&self, id: &str) -> Option<&VmIdx> {
        self.vm_pos.get(id).map(|i| &self.vms[*i])
    }

    pub fn tag_cells(&self, id: &str, cats: &[String]) -> Vec<crate::cell::Cell> {
        let t = self.tags.get(id);
        cats.iter()
            .map(|c| match t.and_then(|m| m.get(c)) {
                Some(v) if !v.is_empty() => crate::cell::Cell::S(v.join(", ")),
                _ => crate::cell::Cell::E,
            })
            .collect()
    }

    /// Custom attribute values for an object, in the order of `names`.
    pub fn field_cells(&self, custom_value: Option<&Node>, names: &[String], obj_types: &[&str]) -> Vec<crate::cell::Cell> {
        let mut by_key: HashMap<&str, &str> = HashMap::new();
        if let Some(cv) = custom_value {
            for v in cv.children.iter() {
                if let (Some(k), Some(val)) = (v.s("key"), v.s("value")) {
                    by_key.insert(k, val);
                }
            }
        }
        names
            .iter()
            .map(|n| {
                let key = self
                    .fields
                    .iter()
                    .find(|f| &f.name == n && (f.mo_type.is_empty() || obj_types.contains(&f.mo_type.as_str())))
                    .map(|f| f.key.as_str());
                match key.and_then(|k| by_key.get(k)) {
                    Some(v) if !v.is_empty() => crate::cell::Cell::S(v.to_string()),
                    _ => crate::cell::Cell::E,
                }
            })
            .collect()
    }

    /// Names of custom attributes applicable to an object type (global ones included),
    /// in definition order, de-duplicated.
    pub fn field_names(&self, types: &[&str]) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for f in &self.fields {
            if (f.mo_type.is_empty() || types.contains(&f.mo_type.as_str())) && seen.insert(f.name.clone()) {
                out.push(f.name.clone());
            }
        }
        out
    }

    /// Tag categories used on objects of the given entity types.
    pub fn tag_categories(&self, types: &[&str]) -> Vec<String> {
        let mut cats = std::collections::BTreeSet::new();
        for (id, m) in &self.tags {
            if types.contains(&self.ty(id)) {
                for c in m.keys() {
                    cats.insert(c.clone());
                }
            }
        }
        cats.into_iter().collect()
    }
}

fn mo_id(n: Option<&Node>) -> Option<String> {
    n.map(|x| x.text.clone()).filter(|s| !s.is_empty())
}

pub fn mo_list(n: Option<&Node>) -> Vec<String> {
    n.map(|x| x.children.iter().map(|c| c.text.clone()).filter(|s| !s.is_empty()).collect()).unwrap_or_default()
}

/// Gather the non-VM inventory and the VM index.
pub async fn gather(vim: &Vim, root: &MoRef, anon: Option<&Anon>, server: &str) -> Result<(Inv, MoRef)> {
    let sc = vim.sc.read().unwrap().clone();
    let api = sc.about.api_version.clone();
    let mut inv = Inv {
        server: server.to_string(),
        vc_uuid: sc.about.instance_uuid.clone(),
        api_version: api.clone(),
        full_name: sc.about.full_name.clone(),
        ..Default::default()
    };
    let view = vim
        .create_container_view(root, &[], true)
        .await
        .context("cannot create an inventory view (CreateContainerView)")?;
    let log = &vim.log;

    // Entities: name + parent of everything (folders, datacenters, clusters, hosts, pools, VMs ...).
    let t = std::time::Instant::now();
    let mut ents = HashMap::new();
    vim.retrieve_view(&view, "ManagedEntity", &["name", "parent"], 5000, |o| {
        let name = o.string("name").unwrap_or_default();
        ents.insert(o.obj.id.clone(), Ent { ty: o.obj.ty.clone(), name, parent: mo_id(o.get("parent")) });
        Ok(())
    })
    .await
    .context("cannot list the inventory (ManagedEntity name/parent)")?;
    log.debug(format!("inventory: {} managed entities in {} ms", ents.len(), t.elapsed().as_millis()));
    inv.ents = ents;

    if let Some(a) = anon {
        // Standalone hosts live in a ComputeResource named after the host: anonymize both alike.
        for e in inv.ents.values_mut() {
            match e.ty.as_str() {
                "HostSystem" | "ComputeResource" => e.name = a.host(&e.name),
                "VirtualMachine" => e.name = a.vm(&e.name),
                _ => {}
            }
        }
    }

    let (dcs, clusters, pools, nets, dvpgs, dvs, dss, pods) = futures::join!(
        fetch(vim, &view, "Datacenter", &["vmFolder", "hostFolder"], 1000),
        fetch(vim, &view, "ClusterComputeResource", &["summary", "configurationEx", "configStatus", "overallStatus", "customValue", "host", "configIssue"], 100),
        fetch(vim, &view, "ResourcePool", &["config", "runtime", "summary", "vm", "owner", "parent"], 500),
        fetch(vim, &view, "Network", &["name"], 2000),
        fetch(vim, &view, "DistributedVirtualPortgroup", &["config", "key", "vm"], 500),
        fetch(vim, &view, "DistributedVirtualSwitch", &["name", "uuid", "config", "summary"], 100),
        fetch(vim, &view, "Datastore", &["summary", "info", "host", "vm", "iormConfiguration", "configStatus", "customValue", "parent"], 500),
        fetch(vim, &view, "StoragePod", &["summary"], 500),
    );
    for o in dcs.context("cannot read datacenters")? {
        let id = o.obj.id.clone();
        inv.dcs.insert(
            id.clone(),
            Dc {
                vm_folder: mo_id(o.get("vmFolder")).unwrap_or_default(),
                host_folder: mo_id(o.get("hostFolder")).unwrap_or_default(),
            },
        );
    }
    inv.clusters = soft(clusters, "clusters", &mut inv.warnings);
    inv.cluster_idx = inv.clusters.iter().enumerate().map(|(i, c)| (c.obj.id.clone(), i)).collect();
    inv.pools = soft(pools, "resource pools", &mut inv.warnings);
    for o in soft(nets, "networks", &mut inv.warnings) {
        inv.networks.insert(o.obj.id.clone(), o.string("name").unwrap_or_default());
    }
    inv.dvpgs = soft(dvpgs, "distributed port groups", &mut inv.warnings);
    for (i, p) in inv.dvpgs.iter().enumerate() {
        if let Some(k) = p.s("key").or_else(|| p.get("config").and_then(|c| c.s("key"))) {
            inv.dvpg_by_key.insert(k.to_string(), i);
        }
        inv.dvpg_by_key.insert(p.obj.id.clone(), i);
    }
    inv.dvs = soft(dvs, "distributed switches", &mut inv.warnings);
    for (i, d) in inv.dvs.iter().enumerate() {
        if let Some(u) = d.s("uuid") {
            inv.dvs_by_uuid.insert(u.to_string(), i);
        }
        inv.dvs_by_id.insert(d.obj.id.clone(), i);
    }
    inv.datastores = soft(dss, "datastores", &mut inv.warnings);
    for (i, d) in inv.datastores.iter().enumerate() {
        inv.ds_by_name.insert(inv.name(&d.obj.id), i);
    }
    for p in soft(pods, "datastore clusters", &mut inv.warnings) {
        inv.pods.insert(p.obj.id.clone(), p);
    }

    // Custom attribute definitions.
    if let Some(cfm) = sc.custom_fields_manager.clone() {
        match vim.retrieve_one(&cfm, &["field"]).await {
            Ok(Some(o)) => {
                if let Some(f) = o.get("field") {
                    for d in f.children.iter() {
                        inv.fields.push(CustomField {
                            key: d.string("key").unwrap_or_default(),
                            name: d.string("name").unwrap_or_default(),
                            mo_type: d.string("managedObjectType").unwrap_or_default(),
                        });
                    }
                }
            }
            Ok(None) => {}
            Err(e) => inv.warnings.push(format!("custom attributes not readable: {e}")),
        }
    }

    // Licenses: a read-only account normally cannot read them (RVTools shows none either).
    if let Some(lm) = sc.license_manager.clone() {
        match vim.retrieve_one(&lm, &["licenses"]).await {
            Ok(Some(o)) => {
                if let Some(l) = o.get("licenses") {
                    inv.licenses = l.children.clone();
                }
                if !o.missing.is_empty() {
                    log.info(format!("licenses not visible to this account ({}); vLicense stays empty, as in RVTools with a read-only role", o.missing[0].1));
                }
            }
            Ok(None) => {}
            Err(e) => log.info(format!("licenses not readable ({e}); vLicense stays empty")),
        }
    }

    // VM index (cheap properties for every VM).
    let t = std::time::Instant::now();
    let mut vms = Vec::new();
    vim.retrieve_view(
        &view,
        "VirtualMachine",
        &[
            "name",
            "runtime.powerState",
            "runtime.host",
            "config.template",
            "summary.config.numCpu",
            "summary.config.memorySizeMB",
            "summary.quickStats.guestMemoryUsage",
            "summary.quickStats.swappedMemory",
            "summary.quickStats.balloonedMemory",
            "parentVApp",
            "datastore",
        ],
        2000,
        |o| {
            let real = o.string("name").unwrap_or_default();
            let name = match anon {
                Some(a) => a.vm(&real),
                None => real.clone(),
            };
            let num = |p: &str| o.get(p).and_then(|n| n.int()).unwrap_or(0);
            vms.push(VmIdx {
                id: o.obj.id.clone(),
                name,
                real_name: real,
                powered_on: o.s("runtime.powerState") == Some("poweredOn"),
                template: o.get("config.template").and_then(|n| n.boolean()).unwrap_or(false),
                host: mo_id(o.get("runtime.host")),
                num_cpu: num("summary.config.numCpu"),
                mem_mb: num("summary.config.memorySizeMB"),
                guest_mem: num("summary.quickStats.guestMemoryUsage"),
                swapped: num("summary.quickStats.swappedMemory"),
                ballooned: num("summary.quickStats.balloonedMemory"),
                vapp: mo_id(o.get("parentVApp")),
                datastores: mo_list(o.get("datastore")),
            });
            Ok(())
        },
    )
    .await
    .context("cannot list virtual machines")?;
    // RVTools lists VMs by name.
    vms.sort_by(|a, b| sort_key(&a.name).cmp(&sort_key(&b.name)).then(a.id.cmp(&b.id)));
    inv.vm_pos = vms.iter().enumerate().map(|(i, v)| (v.id.clone(), i)).collect();
    inv.vms = vms;
    log.debug(format!("inventory: {} VMs indexed in {} ms", inv.vms.len(), t.elapsed().as_millis()));
    let _ = api_at_least(&api, "6.5");
    Ok((inv, view))
}

pub fn sort_key(s: &str) -> String {
    s.to_lowercase()
}

async fn fetch(vim: &Vim, view: &MoRef, ty: &str, paths: &[&str], page: u32) -> Result<Vec<ObjectContent>> {
    let mut out = Vec::new();
    vim.retrieve_view(view, ty, paths, page, |o| {
        out.push(o);
        Ok(())
    })
    .await?;
    Ok(out)
}

fn soft(r: Result<Vec<ObjectContent>>, what: &str, warnings: &mut Vec<String>) -> Vec<ObjectContent> {
    match r {
        Ok(v) => v,
        Err(e) => {
            warnings.push(format!("cannot read {what}: {e:#}"));
            Vec::new()
        }
    }
}
