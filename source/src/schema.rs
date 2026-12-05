//! Workbook layout 4.8.2 (the inventory layout VEAT imports): sheet names, order and
//! column headers. Dynamic columns (custom attributes and vSphere tags) are inserted at
//! their fixed places; see `headers`.

/// Version of the workbook layout the collector writes.
pub const LAYOUT_VERSION: &str = "4.8.2";
/// Name written into file names, vMetaData and the workbook properties.
pub const PRODUCT: &str = "VEAT-Collector";

/// vMetaData "major version": the collector's major.minor version.
pub fn major_version() -> String {
    let v = env!("CARGO_PKG_VERSION");
    v.splitn(3, '.').take(2).collect::<Vec<_>>().join(".")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sheet {
    VInfo,
    VCpu,
    VMemory,
    VDisk,
    VPartition,
    VNetwork,
    VCd,
    VUsb,
    VSnapshot,
    VTools,
    VSource,
    VRp,
    VCluster,
    VHost,
    VHba,
    VNic,
    VSwitch,
    VPort,
    DvSwitch,
    DvPort,
    VScVmk,
    VDatastore,
    VMultiPath,
    VLicense,
    VFileInfo,
    VHealth,
    VMetaData,
}

pub const ALL: [Sheet; 27] = [
    Sheet::VInfo,
    Sheet::VCpu,
    Sheet::VMemory,
    Sheet::VDisk,
    Sheet::VPartition,
    Sheet::VNetwork,
    Sheet::VCd,
    Sheet::VUsb,
    Sheet::VSnapshot,
    Sheet::VTools,
    Sheet::VSource,
    Sheet::VRp,
    Sheet::VCluster,
    Sheet::VHost,
    Sheet::VHba,
    Sheet::VNic,
    Sheet::VSwitch,
    Sheet::VPort,
    Sheet::DvSwitch,
    Sheet::DvPort,
    Sheet::VScVmk,
    Sheet::VDatastore,
    Sheet::VMultiPath,
    Sheet::VLicense,
    Sheet::VFileInfo,
    Sheet::VHealth,
    Sheet::VMetaData,
];

impl Sheet {
    pub fn idx(self) -> usize {
        ALL.iter().position(|s| *s == self).unwrap()
    }
    pub fn name(self) -> &'static str {
        match self {
            Sheet::VInfo => "vInfo",
            Sheet::VCpu => "vCPU",
            Sheet::VMemory => "vMemory",
            Sheet::VDisk => "vDisk",
            Sheet::VPartition => "vPartition",
            Sheet::VNetwork => "vNetwork",
            Sheet::VCd => "vCD",
            Sheet::VUsb => "vUSB",
            Sheet::VSnapshot => "vSnapshot",
            Sheet::VTools => "vTools",
            Sheet::VSource => "vSource",
            Sheet::VRp => "vRP",
            Sheet::VCluster => "vCluster",
            Sheet::VHost => "vHost",
            Sheet::VHba => "vHBA",
            Sheet::VNic => "vNIC",
            Sheet::VSwitch => "vSwitch",
            Sheet::VPort => "vPort",
            Sheet::DvSwitch => "dvSwitch",
            Sheet::DvPort => "dvPort",
            Sheet::VScVmk => "vSC_VMK",
            Sheet::VDatastore => "vDatastore",
            Sheet::VMultiPath => "vMultiPath",
            Sheet::VLicense => "vLicense",
            Sheet::VFileInfo => "vFileInfo",
            Sheet::VHealth => "vHealth",
            Sheet::VMetaData => "vMetaData",
        }
    }
}

/// Columns written as date/time cells.
pub fn is_date_column(sheet: Sheet, header: &str) -> bool {
    match sheet {
        Sheet::VInfo => matches!(header, "PowerOn" | "Suspend time" | "Creation date" | "Change Version"),
        Sheet::VSnapshot => header == "Date / time",
        Sheet::VHost => matches!(header, "Boot time" | "BIOS Date" | "Certificate Start Date" | "Certificate Expiry Date"),
        Sheet::DvSwitch => header == "Created",
        Sheet::VMetaData => header == "xlsx creation datetime",
        _ => false,
    }
}

const VM_HEAD: [&str; 4] = ["VM", "Powerstate", "Template", "SRM Placeholder"];

/// Dynamic column names: custom attributes per object type and tag categories per object type.
#[derive(Clone, Debug, Default)]
pub struct Dynamic {
    pub vm_fields: Vec<String>,
    pub host_fields: Vec<String>,
    pub cluster_fields: Vec<String>,
    pub datastore_fields: Vec<String>,
    pub vm_tags: Vec<String>,
    pub host_tags: Vec<String>,
    pub cluster_tags: Vec<String>,
    pub rp_tags: Vec<String>,
    pub datastore_tags: Vec<String>,
    pub dvs_tags: Vec<String>,
    pub dvpg_tags: Vec<String>,
}

fn v(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// The shared tail of every per-VM tab except vInfo.
fn vm_tail(d: &Dynamic, vmref: bool, tools_lower: bool) -> Vec<String> {
    let mut t = vec!["Annotation".to_string()];
    t.extend(d.vm_fields.iter().cloned());
    t.extend(v(&["Datacenter", "Cluster", "Host", "Folder", "OS according to the configuration file"]));
    t.push(if tools_lower { "OS according to the VMware tools" } else { "OS according to the VMware Tools" }.to_string());
    if vmref {
        t.push("VMRef".to_string());
    }
    t.extend(v(&["VM ID", "VM UUID"]));
    t.extend(d.vm_tags.iter().cloned());
    t.extend(v(&["VI SDK Server", "VI SDK UUID"]));
    t
}

pub fn headers(sheet: Sheet, d: &Dynamic) -> Vec<String> {
    let sdk = || v(&["VI SDK Server", "VI SDK UUID"]);
    match sheet {
        Sheet::VInfo => {
            let mut h = v(&VM_HEAD);
            h.extend(v(&[
                "Config status", "DNS Name", "Connection state", "Guest state", "Heartbeat", "Consolidation Needed", "PowerOn",
                "Suspended To Memory", "Suspend time", "Suspend Interval", "Creation date", "Change Version", "CPUs",
                "Overall Cpu Readiness", "Memory", "Active Memory", "NICs", "Disks", "Total disk capacity MiB",
                "Fixed Passthru HotPlug", "min Required EVC Mode Key", "Latency Sensitivity", "Op Notification Timeout",
                "EnableUUID", "CBT", "Primary IP Address", "Network #1", "Network #2", "Network #3", "Network #4", "Network #5",
                "Network #6", "Network #7", "Network #8", "Num Monitors", "Video Ram KiB", "Resource pool", "Folder ID", "Folder",
                "vApp", "DAS protection", "FT State", "FT Role", "FT Latency", "FT Bandwidth", "FT Sec. Latency",
                "Vm Failover In Progress", "Provisioned MiB", "In Use MiB", "Unshared MiB", "HA Restart Priority",
                "HA Isolation Response", "HA VM Monitoring", "Cluster rule(s)", "Cluster rule name(s)", "Boot Required",
                "Boot delay", "Boot retry delay", "Boot retry enabled", "Boot BIOS setup", "Reboot PowerOff", "EFI Secure boot",
                "Firmware", "HW version", "HW upgrade status", "HW upgrade policy", "HW target", "Path", "Log directory",
                "Snapshot directory", "Suspend directory", "Annotation",
            ]));
            h.extend(d.vm_fields.iter().cloned());
            h.extend(v(&[
                "Datacenter", "Cluster", "Host", "OS according to the configuration file", "OS according to the VMware Tools",
                "Customization Info", "Guest Detailed Data", "VM ID", "SMBIOS UUID", "VM UUID", "VI SDK Server type",
                "VI SDK API Version",
            ]));
            h.extend(d.vm_tags.iter().cloned());
            h.extend(sdk());
            h
        }
        Sheet::VCpu => {
            let mut h = v(&VM_HEAD);
            h.extend(v(&[
                "CPUs", "Sockets", "Cores p/s", "Max", "Overall", "Level", "Shares", "Reservation", "Entitlement",
                "DRS Entitlement", "Limit", "Hot Add", "Hot Remove", "Numa Hotadd Exposed",
            ]));
            h.extend(vm_tail(d, false, false));
            h
        }
        Sheet::VMemory => {
            let mut h = v(&VM_HEAD);
            h.extend(v(&[
                "Size MiB", "Memory Reservation Locked To Max", "Overhead", "Max", "Consumed", "Consumed Overhead", "Private",
                "Shared", "Swapped", "Ballooned", "Active", "Entitlement", "DRS Entitlement", "Level", "Shares", "Reservation",
                "Limit", "Hot Add",
            ]));
            h.extend(vm_tail(d, false, false));
            h
        }
        Sheet::VDisk => {
            let mut h = v(&VM_HEAD);
            h.extend(v(&[
                "Disk", "Disk Key", "Disk UUID", "Disk Path", "Capacity MiB", "Raw", "Disk Mode", "Sharing mode", "Thin",
                "Eagerly Scrub", "Split", "Write Through", "Level", "Shares", "Reservation", "Limit", "Controller", "Label",
                "SCSI Unit #", "Unit #", "Shared Bus", "Path", "Raw LUN ID", "Raw Comp. Mode", "Internal Sort Column",
            ]));
            h.extend(vm_tail(d, false, false));
            h
        }
        Sheet::VPartition => {
            let mut h = v(&VM_HEAD);
            h.extend(v(&["Disk Key", "Disk", "Capacity MiB", "Consumed MiB", "Free MiB", "Free %", "Internal Sort Column"]));
            h.extend(vm_tail(d, false, false));
            h
        }
        Sheet::VNetwork => {
            let mut h = v(&VM_HEAD);
            h.extend(v(&[
                "NIC label", "Adapter", "Network", "Switch", "Connected", "Starts Connected", "Mac Address", "Type", "IPv4 Address",
                "IPv6 Address", "Direct Path IO", "Internal Sort Column",
            ]));
            h.extend(vm_tail(d, false, false));
            h
        }
        Sheet::VCd => {
            let mut h = v(&VM_HEAD);
            h.extend(v(&["Device Node", "Connected", "Starts Connected", "Device Type"]));
            h.extend(vm_tail(d, true, false));
            h
        }
        Sheet::VUsb => {
            let mut h = v(&VM_HEAD);
            h.extend(v(&[
                "Device Node", "Device Type", "Connected", "Family", "Speed", "EHCI enabled", "Auto connect", "Bus number",
                "Unit number",
            ]));
            h.extend(vm_tail(d, true, true));
            h
        }
        Sheet::VSnapshot => {
            let mut h = v(&[
                "VM", "Powerstate", "Name", "Description", "Date / time", "Filename", "Size MiB (vmsn)", "Size MiB (total)",
                "Quiesced", "State",
            ]);
            h.extend(vm_tail(d, false, false));
            h
        }
        Sheet::VTools => {
            let mut h = v(&VM_HEAD);
            h.extend(v(&[
                "VM Version", "Tools", "Tools Version", "Required Version", "Upgradeable", "Upgrade Policy", "Sync time",
                "App status", "Heartbeat status", "Kernel Crash state", "Operation Ready", "State change support",
                "Interactive Guest",
            ]));
            h.extend(vm_tail(d, true, false));
            h
        }
        Sheet::VSource => v(&[
            "Name", "OS type", "API type", "API version", "Version", "Patch level", "Build", "Fullname", "Product name",
            "Product version", "Product line", "Vendor", "VI SDK Server", "VI SDK UUID",
        ]),
        Sheet::VRp => {
            let mut h = v(&[
                "Resource Pool name", "Resource Pool path", "Status", "# VMs total", "# VMs", "# vCPUs", "CPU limit",
                "CPU overheadLimit", "CPU reservation", "CPU level", "CPU shares", "CPU expandableReservation", "CPU maxUsage",
                "CPU overallUsage", "CPU reservationUsed", "CPU reservationUsedForVm", "CPU unreservedForPool",
                "CPU unreservedForVm", "Mem Configured", "Mem limit", "Mem overheadLimit", "Mem reservation", "Mem level",
                "Mem shares", "Mem expandableReservation", "Mem maxUsage", "Mem overallUsage", "Mem reservationUsed",
                "Mem reservationUsedForVm", "Mem unreservedForPool", "Mem unreservedForVm", "QS overallCpuDemand",
                "QS overallCpuUsage", "QS staticCpuEntitlement", "QS distributedCpuEntitlement", "QS balloonedMemory",
                "QS compressedMemory", "QS consumedOverheadMemory", "QS distributedMemoryEntitlement", "QS guestMemoryUsage",
                "QS hostMemoryUsage", "QS overheadMemory", "QS privateMemory", "QS sharedMemory", "QS staticMemoryEntitlement",
                "QS swappedMemory", "Object ID",
            ]);
            h.extend(d.rp_tags.iter().cloned());
            h.extend(sdk());
            h
        }
        Sheet::VCluster => {
            let mut h = v(&[
                "Name", "Config status", "OverallStatus", "NumHosts", "numEffectiveHosts", "TotalCpu", "NumCpuCores",
                "NumCpuThreads", "Effective Cpu", "TotalMemory", "Effective Memory", "Num VMotions", "HA enabled",
                "Failover Level", "AdmissionControlEnabled", "Host monitoring", "HB Datastore Candidate Policy",
                "Isolation Response", "Restart Priority", "Cluster Settings", "Max Failures", "Max Failure Window",
                "Failure Interval", "Min Up Time", "VM Monitoring", "DRS enabled", "DRS default VM behavior", "DRS vmotion rate",
                "DPM enabled", "DPM default behavior", "DPM Host Power Action Rate", "Object ID",
            ]);
            h.extend(d.cluster_fields.iter().cloned());
            h.extend(d.cluster_tags.iter().cloned());
            h.extend(sdk());
            h
        }
        Sheet::VHost => {
            let mut h = v(&[
                "Host", "Datacenter", "Cluster", "Config status", "Compliance Check State", "in Maintenance Mode",
                "in Quarantine Mode", "vSAN Fault Domain Name", "CPU Model", "Speed", "HT Available", "HT Active", "# CPU",
                "Cores per CPU", "# Cores", "CPU usage %", "# Memory", "Memory Tiering Type", "Memory usage %", "Console",
                "# NICs", "# HBAs", "# VMs total", "# VMs", "VMs per Core", "# vCPUs", "vCPUs per Core", "vRAM",
                "VM Used memory", "VM Memory Swapped", "VM Memory Ballooned", "VMotion support", "Storage VMotion support",
                "Current EVC", "Max EVC", "Assigned License(s)", "ATS Heartbeat", "ATS Locking", "Current CPU power man. policy",
                "Supported CPU power man.", "Host Power Policy", "ESX Version", "Boot time", "DNS Servers", "DHCP", "Domain",
                "Domain List", "DNS Search Order", "NTP Server(s)", "NTPD running", "Time Zone", "Time Zone Name", "GMT Offset",
                "Vendor", "Model", "Serial number", "Service tag", "OEM specific string", "BIOS Vendor", "BIOS Version",
                "BIOS Date", "Certificate Issuer", "Certificate Start Date", "Certificate Expiry Date", "Certificate Status",
                "Certificate Subject", "Object ID",
            ]);
            h.extend(d.host_fields.iter().cloned());
            h.extend(d.host_tags.iter().cloned());
            h.push("UUID".to_string());
            h.extend(sdk());
            h
        }
        Sheet::VHba => v(&[
            "Host", "Datacenter", "Cluster", "Device", "Type", "Status", "Bus", "Pci", "Driver", "Model", "WWN", "VI SDK Server",
            "VI SDK UUID",
        ]),
        Sheet::VNic => v(&[
            "Host", "Datacenter", "Cluster", "Network Device", "Driver", "Speed", "Duplex", "MAC", "Switch", "Uplink port", "PCI",
            "WakeOn", "VI SDK Server", "VI SDK UUID",
        ]),
        Sheet::VSwitch => v(&[
            "Host", "Datacenter", "Cluster", "Switch", "# Ports", "Free Ports", "Promiscuous Mode", "Mac Changes",
            "Forged Transmits", "Traffic Shaping", "Width", "Peak", "Burst", "Policy", "Reverse Policy", "Notify Switch",
            "Rolling Order", "Offload", "TSO", "Zero Copy Xmit", "MTU", "VI SDK Server", "VI SDK UUID",
        ]),
        Sheet::VPort => v(&[
            "Host", "Datacenter", "Cluster", "Port Group", "Switch", "VLAN", "Promiscuous Mode", "Mac Changes",
            "Forged Transmits", "Traffic Shaping", "Width", "Peak", "Burst", "Policy", "Reverse Policy", "Notify Switch",
            "Rolling Order", "Offload", "TSO", "Zero Copy Xmit", "VI SDK Server", "VI SDK UUID",
        ]),
        Sheet::DvSwitch => {
            let mut h = v(&[
                "Switch", "Datacenter", "Name", "Vendor", "Version", "Description", "Created", "Host members", "Max Ports",
                "# Ports", "# VMs", "In Traffic Shaping", "In Avg", "In Peak", "In Burst", "Out Traffic Shaping", "Out Avg",
                "Out Peak", "Out Burst", "CDP Type", "CDP Operation", "LACP Name", "LACP Mode", "LACP Load Balance Alg.",
                "Max MTU", "Contact", "Admin Name", "Object ID",
            ]);
            h.extend(d.dvs_tags.iter().cloned());
            h.extend(sdk());
            h
        }
        Sheet::DvPort => {
            let mut h = v(&[
                "Port", "Switch", "Type", "# Ports", "VLAN", "Speed", "Full Duplex", "Blocked", "Allow Promiscuous", "Mac Changes",
                "Active Uplink", "Standby Uplink", "Policy", "Forged Transmits", "In Traffic Shaping", "In Avg", "In Peak",
                "In Burst", "Out Traffic Shaping", "Out Avg", "Out Peak", "Out Burst", "Reverse Policy", "Notify Switch",
                "Rolling Order", "Check Beacon", "Live Port Moving", "Check Duplex", "Check Error %", "Check Speed",
                "Percentage", "Block Override", "Config Reset", "Shaping Override", "Vendor Config Override",
                "Sec. Policy Override", "Teaming Override", "Vlan Override", "Object ID",
            ]);
            h.extend(d.dvpg_tags.iter().cloned());
            h.extend(sdk());
            h
        }
        Sheet::VScVmk => v(&[
            "Host", "Datacenter", "Cluster", "Port Group", "Device", "Mac Address", "DHCP", "IP Address", "IP 6 Address",
            "Subnet mask", "Gateway", "IP 6 Gateway", "MTU", "VI SDK Server", "VI SDK UUID",
        ]),
        Sheet::VDatastore => {
            let mut h = v(&[
                "Name", "Config status", "Address", "Accessible", "Type", "# VMs total", "# VMs", "Capacity MiB",
                "Provisioned MiB", "In Use MiB", "Free MiB", "Free %", "SIOC enabled", "SIOC Threshold", "# Hosts", "Hosts",
                "Cluster name", "Cluster capacity MiB", "Cluster free space MiB", "Block size", "Max Blocks", "# Extents",
                "Major Version", "Version", "VMFS Upgradeable", "MHA", "URL", "Object ID",
            ]);
            h.extend(d.datastore_fields.iter().cloned());
            h.extend(d.datastore_tags.iter().cloned());
            h.extend(sdk());
            h
        }
        Sheet::VMultiPath => {
            let mut h = v(&["Host", "Cluster", "Datacenter", "Datastore", "Disk", "Display name", "Policy", "Oper. State"]);
            for i in 1..=8 {
                h.push(format!("Path {i}"));
                h.push(format!("Path {i} state"));
            }
            h.extend(v(&[
                "vStorage", "Queue depth", "Vendor", "Model", "Revision", "Level", "Serial #", "UUID", "Object ID", "VI SDK Server",
                "VI SDK UUID",
            ]));
            h
        }
        Sheet::VLicense => v(&[
            "Name", "Key", "Labels", "Cost Unit", "Total", "Used", "Expiration Date", "Features", "VI SDK Server", "VI SDK UUID",
        ]),
        Sheet::VFileInfo => v(&[
            "Friendly Path Name", "File Name", "File Type", "File Size in bytes", "Path", "Internal Sort Column", "VI SDK Server",
            "VI SDK UUID",
        ]),
        Sheet::VHealth => v(&["Name", "Message", "Message type", "VI SDK Server", "VI SDK UUID"]),
        Sheet::VMetaData => v(&["VEAT-Collector major version", "VEAT-Collector version", "xlsx creation datetime", "Server"]),
    }
}

/// CSV file name of a sheet (one file per sheet with --csv).
pub fn csv_name(sheet: Sheet) -> String {
    format!("{PRODUCT}_tab{}.csv", sheet.name())
}

/// Workbook file name prefix: `VEAT-Collector_export_all_<YYYY-MM-DD_HH.MM.SS>`.
pub fn export_prefix() -> String {
    format!("{PRODUCT}_export_all_")
}
