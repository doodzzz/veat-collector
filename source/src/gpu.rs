//! GPU sheets — vHostGPU (the physical GPUs of each host) and vVMGPU (the GPU devices of each
//! VM) — and the PCI helpers vNIC uses for the adapter model and PCI IDs.
//!
//! Host side: `hardware.pciDevice` (display controllers from NVIDIA, AMD and Intel), the host's
//! graphics devices (`config.graphicsInfo`, which also lists the VMs using shared graphics),
//! `config.graphicsConfig`, `config.pciPassthruInfo` and `config.sharedPassthruGpuTypes`.
//! SR-IOV virtual functions of a GPU (same IDs on the same bus) are folded into its row.
//! VM side: PCI passthrough devices with a vGPU profile, DirectPath I/O and Dynamic DirectPath I/O
//! backings, and 3D video cards that use the host GPU (vSGA).

use crate::cell::Cell;
use crate::inv::{sort_key, Inv};
use crate::vim::ObjectContent;
use crate::xml::Node;
use std::collections::{BTreeMap, HashMap};

pub type Rows = Vec<(String, Vec<Cell>)>;

/// PCI address in the `dddd:bb:ss.f` form `hardware.pciDevice` uses (lower case; a missing
/// domain becomes 0000).
pub fn norm_pci(s: &str) -> String {
    let t = s.trim().to_ascii_lowercase();
    if t.is_empty() || t.matches(':').count() != 1 { t } else { format!("0000:{t}") }
}

/// A 16-bit PCI ID as four hex digits. vSphere sends them as signed shorts (0x8086 = -32634).
pub fn hex16(v: Option<i64>) -> String {
    v.map(|x| format!("{:04x}", x as i16 as u16)).unwrap_or_default()
}

fn id16(v: Option<i64>) -> Option<u16> {
    v.map(|x| x as i16 as u16)
}

/// `hardware.pciDevice` by PCI address.
pub fn pci_map(hw: Option<&Node>) -> HashMap<String, &Node> {
    hw.map(|h| h.all("pciDevice").filter_map(|p| Some((norm_pci(p.s("id")?), p))).collect()).unwrap_or_default()
}

/// Model, Vendor, VID, DID, SVID, SSID of a PCI device.
pub fn pci_cells(p: Option<&Node>) -> [Cell; 6] {
    let t = |k: &str| Cell::txt(p.and_then(|x| x.s(k)).map(str::trim));
    let h = |k: &str| {
        let s = hex16(p.and_then(|x| x.i(k)));
        if s.is_empty() { Cell::E } else { Cell::S(s) }
    };
    [t("deviceName"), t("vendorName"), h("vendorId"), h("deviceId"), h("subVendorId"), h("subDeviceId")]
}

/// GPU vendors: NVIDIA, AMD (ATI) and Intel. Other display controllers on servers are the
/// management controllers' VGA (Matrox, ASPEED, …) or a nested host's virtual SVGA.
const GPU_VENDORS: [u16; 3] = [0x10de, 0x1002, 0x8086];

fn is_gpu(p: &Node) -> bool {
    let class = id16(p.i("classId")).unwrap_or(0);
    class >> 8 == 0x03 && id16(p.i("vendorId")).is_some_and(|v| GPU_VENDORS.contains(&v))
}

fn graphics_type(t: &str) -> &str {
    match t {
        "basic" => "Basic",
        "shared" => "Shared",
        "direct" => "Direct",
        "sharedDirect" => "Shared Direct",
        other => other,
    }
}

fn capital(s: Option<&str>) -> Cell {
    match s {
        Some(x) if !x.is_empty() => {
            let mut c = x.chars();
            let first = c.next().map(|f| f.to_uppercase().collect::<String>()).unwrap_or_default();
            Cell::S(first + c.as_str())
        }
        _ => Cell::E,
    }
}

#[derive(Clone, Debug, Default)]
pub struct GpuDev {
    pub model: String,
    pub vendor: String,
    pub vid: String,
    pub did: String,
}

/// What the VM pass needs to know about host GPUs.
#[derive(Default)]
pub struct GpuIndex {
    /// (host id, PCI address) -> GPU
    pub dev: HashMap<(String, String), GpuDev>,
    /// (VID, DID) -> GPU model (for Dynamic DirectPath I/O, which names IDs and not a device)
    pub by_ids: HashMap<(String, String), GpuDev>,
    /// VM id -> the GPUs (host id, PCI address) that list it in their graphics information
    pub vm_on: HashMap<String, Vec<(String, String)>>,
}

/// One vHostGPU row before the VM pass adds the VMs using the GPU through passthrough.
pub struct HostGpu {
    sort: String,
    host: String,
    pci: String,
    pre: Vec<Cell>,
    vms: Vec<String>,
    post: Vec<Cell>,
}

/// The GPUs of one host. `loc` = Host, Datacenter, Cluster; `sdk` = the two VI SDK cells.
pub fn host_gpus(h: &ObjectContent, inv: &Inv, loc: &[Cell], sk: &str, sdk: &[Cell], ix: &mut GpuIndex) -> Vec<HostGpu> {
    let id = h.obj.id.as_str();
    let pci = pci_map(h.get("hardware"));
    let gi: HashMap<String, &Node> = h
        .get("config.graphicsInfo")
        .map(|n| n.all("HostGraphicsInfo").filter_map(|g| Some((norm_pci(g.s("pciId")?), g))).collect())
        .unwrap_or_default();
    let passthru: HashMap<String, &Node> = h
        .get("config.pciPassthruInfo")
        .map(|n| n.all("HostPciPassthruInfo").filter_map(|p| Some((norm_pci(p.s("id")?), p))).collect())
        .unwrap_or_default();
    let gcfg = h.get("config.graphicsConfig");
    let default_type = gcfg.and_then(|g| g.s("hostDefaultGraphicsType"));
    let dev_type: HashMap<String, &str> = gcfg
        .map(|g| g.all("deviceType").filter_map(|d| Some((norm_pci(d.s("deviceId")?), d.s("graphicsType")?))).collect())
        .unwrap_or_default();
    let profiles = h
        .get("config.sharedPassthruGpuTypes")
        .map(|n| n.all("string").map(|s| s.text.trim().to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "))
        .unwrap_or_default();

    // Candidates: display controllers of GPU vendors, and every graphics device of the host.
    let mut cand: Vec<String> = pci.iter().filter(|(_, p)| is_gpu(p)).map(|(k, _)| k.clone()).collect();
    for k in gi.keys() {
        if !cand.contains(k) {
            cand.push(k.clone());
        }
    }
    cand.sort();
    // Group by bus and IDs: a GPU and its SR-IOV virtual functions share them. The row is the
    // graphics device of the group, or its lowest address.
    let mut groups: BTreeMap<(String, String, String), Vec<String>> = BTreeMap::new();
    for k in cand {
        let p = pci.get(&k);
        let bus = k.rsplit_once(':').map(|(b, _)| b.to_string()).unwrap_or_default();
        let key = (bus, hex16(p.and_then(|x| x.i("vendorId"))), hex16(p.and_then(|x| x.i("deviceId"))));
        groups.entry(key).or_default().push(k);
    }
    let mut out = Vec::new();
    for members in groups.into_values() {
        let main = members.iter().find(|k| gi.contains_key(*k)).unwrap_or(&members[0]).clone();
        let p = pci.get(&main).copied();
        let g = gi.get(&main).copied();
        let pt = passthru.get(&main).copied();
        let [model, vendor, vid, did, svid, ssid] = pci_cells(p);
        let text = |c: &Cell, alt: Option<&str>| match c {
            Cell::S(s) => s.clone(),
            _ => alt.unwrap_or("").trim().to_string(),
        };
        let dev = GpuDev {
            model: text(&model, g.and_then(|x| x.s("deviceName"))),
            vendor: text(&vendor, g.and_then(|x| x.s("vendorName"))),
            vid: text(&vid, None),
            did: text(&did, None),
        };
        // SR-IOV: the PF's own count when vSphere reports it, else the functions found on the bus.
        let vfs = pt
            .filter(|x| x.b("sriovEnabled") == Some(true))
            .and_then(|x| x.i("numVirtualFunction"))
            .unwrap_or(members.len() as i64 - 1);
        let vms: Vec<String> = g
            .map(|x| x.all("vm").map(|v| v.text.trim().to_string()).filter(|v| !v.is_empty()).collect())
            .unwrap_or_default();
        for v in &vms {
            ix.vm_on.entry(v.clone()).or_default().push((id.to_string(), main.clone()));
        }
        let names: Vec<String> = vms.iter().map(|v| inv.vm(v).map(|x| x.name.clone()).unwrap_or_else(|| v.clone())).collect();
        let configured = if g.is_some() { dev_type.get(&main).copied().or(default_type) } else { None };

        let mut pre = loc.to_vec();
        pre.push(Cell::s(main.clone()));
        pre.extend([
            Cell::txt(Some(&dev.model)),
            Cell::txt(Some(&dev.vendor)),
            vid.clone(),
            did.clone(),
            svid,
            ssid,
        ]);
        pre.push(Cell::txt(g.and_then(|x| x.s("graphicsType")).map(graphics_type)));
        pre.push(Cell::txt(configured.map(graphics_type)));
        pre.push(Cell::int(g.and_then(|x| x.i("memorySizeInKB")).map(|k| k / 1024)));
        pre.push(Cell::bool(pt.and_then(|x| x.b("passthruCapable"))));
        pre.push(Cell::bool(pt.and_then(|x| x.b("passthruEnabled"))));
        pre.push(Cell::bool(pt.and_then(|x| x.b("passthruActive"))));
        pre.push(Cell::I(vfs.max(0)));
        // The assignment policy and the vGPU profiles concern the host's graphics devices only.
        let mut post = vec![if g.is_some() { capital(gcfg.and_then(|x| x.s("sharedPassthruAssignmentPolicy"))) } else { Cell::E }];
        post.push(if g.is_some() { Cell::txt(Some(&profiles)) } else { Cell::E });
        post.extend(sdk.iter().cloned());

        ix.dev.insert((id.to_string(), main.clone()), dev.clone());
        if !dev.vid.is_empty() && !dev.did.is_empty() {
            ix.by_ids.entry((dev.vid.clone(), dev.did.clone())).or_insert(dev);
        }
        out.push(HostGpu { sort: format!("{sk}\u{0}{main}"), host: id.to_string(), pci: main, pre, vms: names, post });
    }
    out
}

/// vHostGPU rows, with the VMs that use each GPU: shared graphics from the host's graphics
/// information, plus DirectPath I/O users found in the VM pass.
pub fn host_rows(gpus: Vec<HostGpu>, users: &HashMap<(String, String), Vec<String>>) -> Rows {
    gpus.into_iter()
        .map(|g| {
            let mut vms = g.vms;
            if let Some(u) = users.get(&(g.host.clone(), g.pci.clone())) {
                vms.extend(u.iter().cloned());
            }
            vms.sort_by_key(|v| sort_key(v));
            vms.dedup();
            let mut r = g.pre;
            r.push(Cell::I(vms.len() as i64));
            r.push(Cell::from(vms.join(", ")));
            r.extend(g.post);
            (g.sort, r)
        })
        .collect()
}

/// One vVMGPU row (the columns between the VM head and tail) and, for DirectPath I/O, the host
/// GPU it holds.
pub struct VmGpu {
    pub cells: Vec<Cell>,
    pub uses: Option<(String, String)>,
}

const VID_NVIDIA: &str = "10de";
const VID_AMD: &str = "1002";

fn dec_or_hex16(s: Option<&str>) -> String {
    // VirtualPCIPassthroughDeviceBackingInfo.deviceId is the host's (signed, decimal) device ID as a string.
    match s.map(str::trim) {
        Some(t) if !t.is_empty() => match t.parse::<i64>() {
            Ok(n) => hex16(Some(n)),
            Err(_) => t.trim_start_matches("0x").to_ascii_lowercase(),
        },
        _ => String::new(),
    }
}

#[allow(clippy::too_many_arguments)]
fn row(dev: &str, kind: &str, profile: Option<&str>, g: Option<&GpuDev>, model_alt: Option<&str>, vid: &str, did: &str, pci: &str) -> Vec<Cell> {
    let model = g.map(|x| x.model.as_str()).filter(|s| !s.is_empty()).or(model_alt);
    vec![
        Cell::txt(Some(dev)),
        Cell::s(kind),
        Cell::txt(profile),
        Cell::txt(model),
        Cell::txt(g.map(|x| x.vendor.as_str())),
        Cell::txt(Some(if vid.is_empty() { g.map(|x| x.vid.as_str()).unwrap_or("") } else { vid })),
        Cell::txt(Some(if did.is_empty() { g.map(|x| x.did.as_str()).unwrap_or("") } else { did })),
        Cell::txt(Some(pci)),
    ]
}

/// The GPU devices of one VM. `devices` = config.hardware.device; `host` = runtime.host.
pub fn vm_gpus(ix: &GpuIndex, devices: &[&Node], vm_id: &str, host: Option<&str>, powered_on: bool) -> Vec<VmGpu> {
    let mut out = Vec::new();
    let mut on: Vec<&(String, String)> = ix.vm_on.get(vm_id).map(|v| v.iter().collect()).unwrap_or_default();
    on.sort();
    let mut next_on = 0usize;
    let mut has_vgpu = false;
    for d in devices.iter().filter(|d| d.ty() == "VirtualPCIPassthrough") {
        let label = d.s("deviceInfo.label").unwrap_or("").trim();
        let Some(b) = d.child("backing") else { continue };
        let (cells, uses) = match b.ty() {
            "VirtualPCIPassthroughVmiopBackingInfo" => {
                has_vgpu = true;
                // The n-th vGPU of a running VM is taken to be on the n-th GPU listing it.
                let at = on.get(next_on).copied();
                next_on += 1;
                let g = at.and_then(|k| ix.dev.get(k));
                let mut c = row(label, "vGPU", b.s("vgpu"), g, None, "", "", at.map(|k| k.1.as_str()).unwrap_or(""));
                c.extend([Cell::E, Cell::bool(b.b("migrateSupported")), Cell::E, Cell::E]);
                (c, None)
            }
            "VirtualPCIPassthroughDeviceBackingInfo" => {
                let pci = norm_pci(b.s("id").unwrap_or(""));
                let vid = hex16(b.i("vendorId"));
                let did = dec_or_hex16(b.s("deviceId"));
                let g = host.and_then(|h| ix.dev.get(&(h.to_string(), pci.clone()))).or_else(|| ix.by_ids.get(&(vid.clone(), did.clone())));
                if g.is_none() && vid != VID_NVIDIA && vid != VID_AMD {
                    continue; // DirectPath I/O of something that is not a GPU
                }
                let mut c = row(label, "DirectPath I/O", None, g, b.s("deviceName"), &vid, &did, &pci);
                c.extend([Cell::E, Cell::E, Cell::E, Cell::E]);
                (c, host.filter(|_| !pci.is_empty()).map(|h| (h.to_string(), pci)))
            }
            "VirtualPCIPassthroughDynamicBackingInfo" => {
                let allowed: Vec<(String, String)> =
                    b.all("allowedDevice").map(|a| (hex16(a.i("vendorId")), hex16(a.i("deviceId")))).collect();
                let g = allowed.iter().find_map(|k| ix.by_ids.get(k));
                let first = allowed.first().cloned().unwrap_or_default();
                if g.is_none() && !allowed.iter().any(|(v, _)| v == VID_NVIDIA || v == VID_AMD) {
                    continue;
                }
                let assigned = norm_pci(b.s("assignedId").unwrap_or(""));
                let mut c = row(label, "Dynamic DirectPath I/O", None, g, None, &first.0, &first.1, &assigned);
                c.extend([Cell::txt(b.s("customLabel")), Cell::E, Cell::E, Cell::E]);
                let uses = host.filter(|_| powered_on && !assigned.is_empty()).map(|h| (h.to_string(), assigned));
                (c, uses)
            }
            _ => continue,
        };
        out.push(VmGpu { cells, uses });
    }
    // 3D graphics on the host GPU (vSGA): hardware renderer, or automatic on a GPU that lists the VM.
    if !has_vgpu {
        for d in devices.iter().filter(|d| d.ty() == "VirtualMachineVideoCard") {
            let renderer = d.s("use3dRenderer").unwrap_or("");
            let listed = !on.is_empty();
            if d.b("enable3DSupport") != Some(true) || !(renderer == "hardware" || (renderer == "automatic" && listed)) {
                continue;
            }
            let at = on.first().copied();
            let g = at.and_then(|k| ix.dev.get(k));
            let label = d.s("deviceInfo.label").unwrap_or("").trim();
            let mut c = row(label, "Shared graphics (vSGA)", None, g, None, "", "", at.map(|k| k.1.as_str()).unwrap_or(""));
            c.extend([Cell::E, Cell::E, capital(Some(renderer)), Cell::int(d.i("graphicsMemorySizeInKB").map(|k| k / 1024))]);
            out.push(VmGpu { cells: c, uses: None });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    fn node(s: &str) -> Node {
        let doc = xml::parse(s.as_bytes()).unwrap();
        if doc.name == "#document" { doc.children.into_iter().next().unwrap() } else { doc }
    }

    #[test]
    fn ids_and_addresses() {
        assert_eq!(hex16(Some(-32634)), "8086");
        assert_eq!(hex16(Some(4318)), "10de");
        assert_eq!(hex16(None), "");
        assert_eq!(norm_pci("3B:00.0"), "0000:3b:00.0");
        assert_eq!(norm_pci("0000:3b:00.0"), "0000:3b:00.0");
        assert_eq!(dec_or_hex16(Some("8373")), "20b5");
        assert_eq!(dec_or_hex16(Some("-32634")), "8086");
        let p = node("<pciDevice><id>0000:3b:00.0</id><classId>512</classId><vendorId>-32634</vendorId><deviceId>5491</deviceId><subVendorId>-32634</subVendorId><subDeviceId>2</subDeviceId><vendorName>Intel(R)</vendorName><deviceName>Ethernet Controller X710 for 10GbE SFP+</deviceName></pciDevice>");
        let c = pci_cells(Some(&p));
        assert!(matches!(&c[0], Cell::S(s) if s == "Ethernet Controller X710 for 10GbE SFP+"));
        assert!(matches!(&c[2], Cell::S(s) if s == "8086"));
        assert!(matches!(&c[3], Cell::S(s) if s == "1573"));
        assert!(matches!(&c[5], Cell::S(s) if s == "0002"));
        assert!(!is_gpu(&p));
        let gpu = node("<pciDevice><id>0000:af:00.0</id><classId>770</classId><vendorId>4318</vendorId><deviceId>8373</deviceId></pciDevice>");
        assert!(is_gpu(&gpu));
        let bmc = node("<pciDevice><id>0000:03:00.0</id><classId>768</classId><vendorId>4139</vendorId><deviceId>1336</deviceId></pciDevice>");
        assert!(!is_gpu(&bmc), "Matrox VGA of the management controller");
    }
}
