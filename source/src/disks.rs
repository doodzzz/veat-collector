//! vHostDisk — the storage devices each host owns: every local disk and every NVMe device, with
//! size, transport and what already uses it (vSAN, VMFS, an NVMe memory tier, ESX itself), plus
//! the host's memory tiering settings for vHost. VEAT reads it to judge NVMe memory tiering.
//!
//! Partitions come from `HostStorageSystem.RetrieveDiskPartitionInfo` (System.Read), one call per
//! host for its selected devices, a few hosts at a time.

use crate::cell::Cell;
use crate::hostrows::Rows;
use crate::util::mib;
use crate::vim::{api_at_least, MoRef, ObjectContent, Vim};
use crate::xml::{esc, Node};
use futures::stream::{self, StreamExt};
use std::collections::{BTreeSet, HashMap};

/// Partition type GUID of an NVMe memory tier partition (`esxcli system tierdevice create`).
pub const TIER_GUID: &str = "B3676DDDA38A4CD6B970718D7F873811";

/// What a partition is used for, from its type name or GPT type GUID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Use {
    Tier,
    Vsan,
    Vmfs,
    System,
    Vffs,
    Other,
}

impl Use {
    pub fn label(self) -> &'static str {
        match self {
            Use::Tier => "Memory tier",
            Use::Vsan => "vSAN",
            Use::Vmfs => "VMFS",
            Use::System => "ESX system",
            Use::Vffs => "VFFS",
            Use::Other => "Other partitions",
        }
    }
}

fn norm_guid(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_hexdigit()).collect::<String>().to_ascii_uppercase()
}

/// Classify one partition (`HostDiskPartitionAttributes`): `type` holds a known name, or the GUID
/// / number for types the API has no name for; `guid` (GPT) holds the type GUID when present.
pub fn classify(ty: &str, guid: &str) -> Use {
    let g = if guid.is_empty() { norm_guid(ty) } else { norm_guid(guid) };
    match g.as_str() {
        TIER_GUID => return Use::Tier,
        "381CFCCC728811E092EE000C2911D0B2" => return Use::Vsan,
        "AA31E02A400F11DB9590000C2911D1B8" => return Use::Vmfs,
        // vmkDiagnostic, VMware reserved, VMFS-L (OSData), basic data (bootbanks), EFI system
        "9D27538040AD11DBBF97000C2911D1B8"
        | "9198EFFC31C011DB8F78000C2911D1B8"
        | "4EB2EA3978554790A79EFAE495E21F8D"
        | "EBD0A0A2B9E5443387C068B6B72699C7"
        | "C12A7328F81F11D2BA4B00A0C93EC93B" => return Use::System,
        _ => {}
    }
    match ty.trim() {
        "vmfs" => Use::Vmfs,
        "vmkDiagnostic" => Use::System,
        "vffs" => Use::Vffs,
        "vsan" => Use::Vsan,
        _ => Use::Other,
    }
}

/// Partitions of one device: how many and what uses them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parts {
    pub count: usize,
    pub uses: BTreeSet<Use>,
    pub format: String,
}

/// One `HostDiskPartitionInfo` returnval -> (device path or name, partitions).
pub fn parse_partitions(n: &Node) -> Option<(String, Parts)> {
    let dev = n.s("deviceName")?.to_string();
    let spec = n.child("spec");
    let mut p = Parts { format: spec.and_then(|s| s.s("partitionFormat")).unwrap_or("").to_string(), ..Default::default() };
    for a in spec.map(|s| s.all("partition").collect::<Vec<_>>()).unwrap_or_default() {
        p.count += 1;
        p.uses.insert(classify(a.s("type").unwrap_or(""), a.s("guid").unwrap_or("")));
    }
    Some((dev, p))
}

/// True for an NVMe device: NVMe adapter (PCIe, RDMA, TCP, FC-NVMe), an nvme driver, or the
/// t10.NVMe / "NVMe" naming ESX gives local NVMe namespaces.
fn is_nvme(lun: &Node, hba: Option<&Node>) -> bool {
    if let Some(a) = hba {
        if matches!(a.ty(), "HostPcieHba" | "HostRdmaHba" | "HostTcpHba") || a.s("storageProtocol") == Some("nvme") {
            return true;
        }
        if a.s("driver").is_some_and(|d| d.to_ascii_lowercase().starts_with("nvme")) {
            return true;
        }
    }
    let cn = lun.s("canonicalName").unwrap_or("");
    cn.starts_with("t10.NVMe") || lun.s("vendor").is_some_and(|v| v.trim().eq_ignore_ascii_case("NVMe"))
}

fn transport_label(t: &str) -> &str {
    match t {
        "HostPcieTargetTransport" => "PCIe",
        "HostBlockAdapterTargetTransport" => "Block",
        "HostParallelScsiTargetTransport" => "Parallel SCSI",
        "HostSerialAttachedTargetTransport" => "SAS",
        "HostFibreChannelTargetTransport" => "Fibre Channel",
        "HostFibreChannelOverEthernetTargetTransport" => "FCoE",
        "HostInternetScsiTargetTransport" => "iSCSI",
        "HostRdmaTargetTransport" => "RDMA",
        "HostTcpTargetTransport" => "TCP",
        other => other,
    }
}

fn nvme_transport(t: &str) -> &str {
    match t {
        "pcie" => "PCIe",
        "rdma" => "RDMA",
        "tcp" => "TCP",
        "fibreChannel" => "Fibre Channel",
        "loopback" => "Loopback",
        other => other,
    }
}

/// A disk the sheet lists, with what the rows need.
struct Dev<'a> {
    lun: &'a Node,
    hba: Option<&'a Node>,
    transport: String,
    nvme: bool,
}

/// The host's disks for vHostDisk: local disks and NVMe devices (`HostScsiDisk` only).
fn devices<'a>(sd: &'a Node) -> Vec<Dev<'a>> {
    let hbas: HashMap<&str, &Node> = sd.all("hostBusAdapter").filter_map(|a| Some((a.s("key")?, a))).collect();
    let mp: HashMap<&str, &Node> = sd.at_all("multipathInfo.lun").into_iter().filter_map(|l| Some((l.s("lun")?, l))).collect();
    // NVMe namespaces -> controller transport (pcie, rdma, tcp, fibreChannel)
    let mut ns_transport: HashMap<String, String> = HashMap::new();
    for c in sd.at_all("nvmeTopology.adapter.connectedController") {
        let t = c.s("transportType").unwrap_or("").to_string();
        for ns in c.all("attachedNamespace") {
            if let Some(name) = ns.s("name") {
                ns_transport.insert(name.to_string(), t.clone());
            }
        }
    }
    let mut out = Vec::new();
    for lun in sd.all("scsiLun") {
        if lun.ty() != "HostScsiDisk" {
            continue;
        }
        let paths: Vec<&Node> = lun.s("key").and_then(|k| mp.get(k)).map(|m| m.all("path").collect()).unwrap_or_default();
        let hba = paths.first().and_then(|p| p.s("adapter")).and_then(|k| hbas.get(k)).copied();
        let nvme = is_nvme(lun, hba);
        let local = lun.b("localDisk").unwrap_or(false);
        if !(local || nvme) {
            continue;
        }
        let cn = lun.s("canonicalName").unwrap_or("");
        let transport = match ns_transport.get(cn) {
            Some(t) => nvme_transport(t).to_string(),
            None => paths.first().and_then(|p| p.child("transport")).map(|t| transport_label(t.ty()).to_string()).unwrap_or_default(),
        };
        out.push(Dev { lun, hba, transport, nvme });
    }
    out
}

/// Device paths of the disks vHostDisk lists, for RetrieveDiskPartitionInfo.
pub fn device_paths(h: &ObjectContent) -> Vec<String> {
    let Some(sd) = h.get("config.storageDevice") else { return Vec::new() };
    devices(sd).iter().filter_map(|d| d.lun.string("devicePath")).collect()
}

/// Partitions per host id and device (keyed by device path and by canonical name).
pub async fn partitions(vim: &Vim, hosts: &[ObjectContent]) -> HashMap<String, HashMap<String, Parts>> {
    let jobs: Vec<(String, MoRef, Vec<String>)> = hosts
        .iter()
        .filter_map(|h| {
            let ss = h.get("configManager.storageSystem").and_then(MoRef::from_node)?;
            let paths = device_paths(h);
            (!paths.is_empty()).then(|| (h.obj.id.clone(), ss, paths))
        })
        .collect();
    let mut failed = 0usize;
    let results: Vec<(String, Option<HashMap<String, Parts>>)> = stream::iter(jobs)
        .map(|(id, ss, paths)| async move {
            let args: String = paths.iter().map(|p| format!("<devicePath>{}</devicePath>", esc(p))).collect();
            match vim.invoke("RetrieveDiskPartitionInfo", &ss, &args).await {
                Ok(rv) => {
                    let mut m = HashMap::new();
                    for n in &rv {
                        if let Some((dev, p)) = parse_partitions(n) {
                            let short = dev.rsplit('/').next().unwrap_or(&dev).to_string();
                            m.insert(short, p.clone());
                            m.insert(dev, p);
                        }
                    }
                    (id, Some(m))
                }
                Err(e) => {
                    vim.log.debug(format!("partition info of host {id} not readable: {e}"));
                    (id, None)
                }
            }
        })
        .buffer_unordered(8)
        .collect()
        .await;
    let mut out = HashMap::new();
    for (id, m) in results {
        match m {
            Some(m) => {
                out.insert(id, m);
            }
            None => failed += 1,
        }
    }
    if failed > 0 {
        vim.log.warn(format!("vHostDisk: partitions of {failed} host(s) could not be read; 'Used by' stays empty for them"));
    }
    out
}

/// vSAN disk group roles from `config.vsanHostConfig` (OSA disk mappings): canonical name -> role.
fn vsan_roles(h: &ObjectContent) -> (HashMap<String, &'static str>, bool) {
    let mut m = HashMap::new();
    let cfg = h.get("config.vsanHostConfig");
    let esa = cfg.and_then(|c| c.b("vsanEsaEnabled")).unwrap_or(false);
    if let Some(c) = cfg {
        for dm in c.at_all("storageInfo.diskMapping") {
            if let Some(n) = dm.s("ssd.canonicalName") {
                m.insert(n.to_string(), "OSA cache");
            }
            for d in dm.all("nonSsd") {
                if let Some(n) = d.s("canonicalName") {
                    m.insert(n.to_string(), "OSA capacity");
                }
            }
        }
    }
    (m, esa)
}

/// vHostDisk rows of one host. `vmfs` maps device canonical name -> VMFS datastore names mounted
/// on this host; `parts` is this host's partition table (None when it could not be read).
pub fn rows(
    h: &ObjectContent,
    loc: &[Cell],
    sk: &str,
    sdk: &[Cell],
    vmfs: &HashMap<String, Vec<String>>,
    parts: Option<&HashMap<String, Parts>>,
) -> Rows {
    let mut out = Rows::new();
    let Some(sd) = h.get("config.storageDevice") else { return out };
    let (vsan, esa) = vsan_roles(h);
    for (i, d) in devices(sd).iter().enumerate() {
        let lun = d.lun;
        let cn = lun.s("canonicalName").unwrap_or("");
        let p = parts.and_then(|m| lun.s("devicePath").and_then(|dp| m.get(dp)).or_else(|| m.get(cn)));
        let ds = vmfs.get(cn).cloned().unwrap_or_default();
        let vsan_role = vsan.get(cn).copied().map(|s| s.to_string()).or_else(|| {
            p.filter(|p| p.uses.contains(&Use::Vsan)).map(|_| if esa { "ESA" } else { "vSAN" }.to_string())
        });
        let mut uses: BTreeSet<Use> = p.map(|p| p.uses.clone()).unwrap_or_default();
        if vsan_role.is_some() {
            uses.insert(Use::Vsan);
        }
        if !ds.is_empty() {
            uses.insert(Use::Vmfs);
        }
        let used_by = if !uses.is_empty() {
            uses.iter().map(|u| u.label()).collect::<Vec<_>>().join(", ")
        } else if p.is_some() {
            "Free".to_string()
        } else {
            String::new()
        };
        let cap = lun.i("capacity.block").zip(lun.i("capacity.blockSize")).map(|(b, s)| b.saturating_mul(s));
        let mut r = loc.to_vec();
        r.push(Cell::s(cn));
        r.push(Cell::txt(lun.s("displayName")));
        r.push(Cell::B(d.nvme));
        r.push(Cell::bool(lun.b("localDisk")));
        r.push(Cell::bool(lun.b("ssd")));
        r.push(Cell::from(d.transport.clone()));
        r.push(Cell::txt(d.hba.and_then(|a| a.s("device"))));
        r.push(Cell::txt(d.hba.and_then(|a| a.s("model"))));
        r.push(Cell::txt(d.hba.and_then(|a| a.s("driver"))));
        r.push(Cell::from(lun.s("vendor").unwrap_or("").trim().to_string()));
        r.push(Cell::from(lun.s("model").unwrap_or("").trim().to_string()));
        r.push(Cell::from(lun.s("revision").unwrap_or("").trim().to_string()));
        r.push(Cell::from(lun.s("serialNumber").unwrap_or("").trim().to_string()));
        r.push(Cell::int(mib(cap)));
        r.push(Cell::int(lun.i("capacity.blockSize")));
        r.push(Cell::from(lun.all("operationalState").map(|s| s.text.trim().to_string()).collect::<Vec<_>>().join(", ")));
        r.push(Cell::int(p.map(|p| p.count as i64)));
        r.push(Cell::from(used_by));
        r.push(Cell::from(ds.join(", ")));
        r.push(Cell::from(vsan_role.unwrap_or_default()));
        r.push(Cell::bool(p.map(|p| p.uses.contains(&Use::Tier))));
        r.extend(sdk.iter().cloned());
        out.push((format!("{sk}\u{0}{i:06}"), r));
    }
    out
}

/// vHost memory tiering columns: NVMe tier MiB (from `hardware.memoryTierInfo`), the
/// Mem.TierNvmePct setting, and persistent memory MiB.
pub fn tier_cells(hw: Option<&Node>, pct: Option<i64>) -> [Cell; 3] {
    let nvme = hw.map(|x| x.all("memoryTierInfo").filter(|t| t.s("type").is_some_and(|s| s.eq_ignore_ascii_case("NVMe"))).filter_map(|t| t.i("size")).sum::<i64>());
    let pmem_tier: i64 = hw.map(|x| x.all("memoryTierInfo").filter(|t| t.s("type").is_some_and(|s| s.eq_ignore_ascii_case("PMem"))).filter_map(|t| t.i("size")).sum()).unwrap_or(0);
    let pmem = hw.and_then(|x| x.i("persistentMemoryInfo.capacityInMB")).filter(|v| *v > 0).or_else(|| mib(Some(pmem_tier)).filter(|v| *v > 0));
    [Cell::int(nvme.map(|v| mib(Some(v)).unwrap_or(0))), Cell::int(pct), Cell::int(pmem.or(hw.map(|_| 0)))]
}

/// Hosts whose ESX knows Mem.TierNvmePct (8.0 Update 3 and later).
pub fn knows_tier_pct(h: &ObjectContent) -> bool {
    h.get("summary.config.product").and_then(|p| p.s("version")).is_some_and(|v| api_at_least(v, "8.0.3"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    fn node(s: &str) -> Node {
        let doc = xml::parse(s.as_bytes()).unwrap();
        if doc.name == "#document" { doc.children.into_iter().next().unwrap() } else { doc }
    }

    const XSI: &str = r#"xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance""#;

    fn storage() -> Node {
        node(&format!(
            r#"<val {XSI} xsi:type="HostStorageDeviceInfo">
<hostBusAdapter xsi:type="HostPcieHba"><key>key-vim.host.PcieHba-vmhba2</key><device>vmhba2</device><model>Dell Ent NVMe P5600 MU U.2 3.2TB</model><driver>nvme_pcie</driver></hostBusAdapter>
<hostBusAdapter xsi:type="HostPcieHba"><key>key-vim.host.PcieHba-vmhba3</key><device>vmhba3</device><model>Dell Ent NVMe P5600 MU U.2 3.2TB</model><driver>nvme_pcie</driver></hostBusAdapter>
<hostBusAdapter xsi:type="HostBlockHba"><key>key-vim.host.BlockHba-vmhba0</key><device>vmhba0</device><model>BOSS-S2</model><driver>ahci</driver></hostBusAdapter>
<hostBusAdapter xsi:type="HostFibreChannelHba"><key>key-vim.host.FibreChannelHba-vmhba5</key><device>vmhba5</device><model>QLE2772</model><driver>qlnativefc</driver><storageProtocol>scsi</storageProtocol></hostBusAdapter>
<scsiLun xsi:type="HostScsiDisk"><key>k1</key><canonicalName>t10.NVMe____Dell_Ent_NVMe_P5600_MU_U.2_3.2TB________0001</canonicalName><displayName>Local NVMe Disk (t10.NVMe____Dell_Ent_NVMe_P5600_MU_U.2_3.2TB________0001)</displayName><vendor>NVMe    </vendor><model>Dell Ent NVMe P5600 MU U.2 3.2TB</model><revision>1.0.0PE3</revision><serialNumber>PHAB0001</serialNumber><devicePath>/vmfs/devices/disks/t10.NVMe____Dell_Ent_NVMe_P5600_MU_U.2_3.2TB________0001</devicePath><operationalState>ok</operationalState><capacity><blockSize>512</blockSize><block>6251233968</block></capacity><localDisk>true</localDisk><ssd>true</ssd></scsiLun>
<scsiLun xsi:type="HostScsiDisk"><key>k2</key><canonicalName>t10.NVMe____Dell_Ent_NVMe_P5600_MU_U.2_3.2TB________0002</canonicalName><vendor>NVMe</vendor><model>Dell Ent NVMe P5600 MU U.2 3.2TB</model><devicePath>/vmfs/devices/disks/t10.NVMe____Dell_Ent_NVMe_P5600_MU_U.2_3.2TB________0002</devicePath><operationalState>ok</operationalState><capacity><blockSize>512</blockSize><block>6251233968</block></capacity><localDisk>true</localDisk><ssd>true</ssd></scsiLun>
<scsiLun xsi:type="HostScsiDisk"><key>k3</key><canonicalName>t10.ATA_____Dell_BOSS_N1</canonicalName><vendor>ATA</vendor><model>Dell BOSS-N1</model><devicePath>/vmfs/devices/disks/t10.ATA_____Dell_BOSS_N1</devicePath><capacity><blockSize>512</blockSize><block>937637552</block></capacity><localDisk>true</localDisk><ssd>true</ssd></scsiLun>
<scsiLun xsi:type="HostScsiDisk"><key>k4</key><canonicalName>naa.600a098038303053</canonicalName><vendor>NETAPP</vendor><model>LUN C-Mode</model><devicePath>/vmfs/devices/disks/naa.600a098038303053</devicePath><capacity><blockSize>512</blockSize><block>4294967296</block></capacity><localDisk>false</localDisk><ssd>true</ssd></scsiLun>
<scsiLun xsi:type="HostScsiTopologyLun"><key>k9</key></scsiLun>
<multipathInfo><lun><key>m1</key><lun>k1</lun><path><adapter>key-vim.host.PcieHba-vmhba2</adapter><transport xsi:type="HostPcieTargetTransport"/></path></lun>
<lun><key>m2</key><lun>k2</lun><path><adapter>key-vim.host.PcieHba-vmhba3</adapter><transport xsi:type="HostPcieTargetTransport"/></path></lun>
<lun><key>m3</key><lun>k3</lun><path><adapter>key-vim.host.BlockHba-vmhba0</adapter><transport xsi:type="HostBlockAdapterTargetTransport"/></path></lun>
<lun><key>m4</key><lun>k4</lun><path><adapter>key-vim.host.FibreChannelHba-vmhba5</adapter><transport xsi:type="HostFibreChannelTargetTransport"/></path></lun></multipathInfo>
<nvmeTopology><adapter><adapter>key-vim.host.PcieHba-vmhba2</adapter><connectedController><transportType>pcie</transportType><attachedNamespace><name>t10.NVMe____Dell_Ent_NVMe_P5600_MU_U.2_3.2TB________0001</name></attachedNamespace></connectedController></adapter></nvmeTopology>
</val>"#
        ))
    }

    #[test]
    fn partition_types() {
        assert_eq!(classify("vmfs", ""), Use::Vmfs);
        assert_eq!(classify("B3676DDD-A38A-4CD6-B970-718D7F873811", ""), Use::Tier);
        assert_eq!(classify("none", "b3676ddda38a4cd6b970718d7f873811"), Use::Tier);
        assert_eq!(classify("381CFCCC728811E092EE000C2911D0B2", ""), Use::Vsan);
        assert_eq!(classify("vmkDiagnostic", ""), Use::System);
        assert_eq!(classify("4EB2EA3978554790A79EFAE495E21F8D", ""), Use::System);
        assert_eq!(classify("linuxNative", ""), Use::Other);
        let pi = node(&format!(
            r#"<returnval {XSI} xsi:type="HostDiskPartitionInfo"><deviceName>/vmfs/devices/disks/t10.X</deviceName><spec><partitionFormat>gpt</partitionFormat><partition><partition>1</partition><startSector>2048</startSector><endSector>536870911</endSector><type>B3676DDDA38A4CD6B970718D7F873811</type><logical>false</logical><attributes>0</attributes></partition><partition><partition>2</partition><type>vmfs</type><guid>AA31E02A400F11DB9590000C2911D1B8</guid></partition></spec></returnval>"#
        ));
        let (dev, p) = parse_partitions(&pi).unwrap();
        assert_eq!(dev, "/vmfs/devices/disks/t10.X");
        assert_eq!(p.count, 2);
        assert_eq!(p.format, "gpt");
        assert!(p.uses.contains(&Use::Tier) && p.uses.contains(&Use::Vmfs));
    }

    #[test]
    fn disk_rows() {
        let sd = storage();
        let mut h = ObjectContent { obj: MoRef::new("HostSystem", "host-1"), props: vec![], missing: vec![] };
        let mut sd = sd;
        sd.name = "config.storageDevice".into();
        h.props.push(sd);
        let mut vs = node(&format!(r#"<val {XSI} xsi:type="VsanHostConfigInfo"><enabled>true</enabled><vsanEsaEnabled>true</vsanEsaEnabled></val>"#));
        vs.name = "config.vsanHostConfig".into();
        h.props.push(vs);
        let paths = device_paths(&h);
        assert_eq!(paths.len(), 3, "two NVMe + the boot device; the SAN LUN and the topology LUN are left out");
        let mut parts = HashMap::new();
        parts.insert(paths[0].clone(), Parts::default());
        parts.insert(
            paths[1].clone(),
            Parts { count: 1, uses: [Use::Vsan].into_iter().collect(), format: "gpt".into() },
        );
        parts.insert(
            paths[2].clone(),
            Parts { count: 7, uses: [Use::System].into_iter().collect(), format: "gpt".into() },
        );
        let loc = [Cell::s("esx01"), Cell::s("DC"), Cell::s("CL")];
        let sdk = [Cell::s("vc"), Cell::s("uuid")];
        let rows = rows(&h, &loc, "esx01", &sdk, &HashMap::new(), Some(&parts));
        assert_eq!(rows.len(), 3);
        let r = &rows[0].1;
        let col = |r: &Vec<Cell>, i: usize| r[i].to_csv();
        assert_eq!(col(r, 3), "t10.NVMe____Dell_Ent_NVMe_P5600_MU_U.2_3.2TB________0001");
        assert_eq!(col(r, 5), "True"); // NVMe
        assert_eq!(col(r, 8), "PCIe");
        assert_eq!(col(r, 9), "vmhba2");
        assert_eq!(col(r, 11), "nvme_pcie");
        assert_eq!(col(r, 12), "NVMe");
        assert_eq!(col(r, 13), "Dell Ent NVMe P5600 MU U.2 3.2TB");
        assert_eq!(col(r, 16), "3052360"); // MiB
        assert_eq!(col(r, 20), "Free");
        assert_eq!(col(r, 23), "False");
        let r2 = &rows[1].1;
        assert_eq!(col(r2, 20), "vSAN");
        assert_eq!(col(r2, 22), "ESA");
        let r3 = &rows[2].1;
        assert_eq!(col(r3, 5), "False");
        assert_eq!(col(r3, 8), "Block");
        assert_eq!(col(r3, 20), "ESX system");
        // no partition data: Used by unknown, not "Free"
        let rows = super::rows(&h, &loc, "esx01", &sdk, &HashMap::new(), None);
        assert_eq!(rows[0].1[20].to_csv(), "");
        assert_eq!(rows[0].1.len(), crate::schema::headers(crate::schema::Sheet::VHostDisk, &Default::default()).len());
    }

    #[test]
    fn tier_columns() {
        let hw = node(&format!(
            r#"<val {XSI}><memoryTierInfo><name>DRAM</name><type>DRAM</type><size>549755813888</size></memoryTierInfo><memoryTierInfo><name>NVMe</name><type>NVMe</type><size>549755813888</size></memoryTierInfo></val>"#
        ));
        let c = tier_cells(Some(&hw), Some(100));
        assert_eq!(c[0].to_csv(), "524288");
        assert_eq!(c[1].to_csv(), "100");
        assert_eq!(c[2].to_csv(), "0");
        let none = node(&format!(r#"<val {XSI}><memorySize>1</memorySize></val>"#));
        let c = tier_cells(Some(&none), None);
        assert_eq!(c[0].to_csv(), "0");
        assert_eq!(c[1].to_csv(), "");
    }
}
