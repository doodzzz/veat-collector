//! Workbook layout: the inventory sheets VEAT imports, then the Supervisor and VPC sheets.
//! Sheet names, order and column headers. Dynamic columns (custom attributes and vSphere
//! tags) are inserted at their fixed places; see `headers`.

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
    VHostGpu,
    VVmGpu,
    VHostDisk,
    VSupervisor,
    VSupervisorNet,
    VSupervisorService,
    VNamespace,
    VVmClass,
    VZone,
    VNsxProject,
    VVpc,
    VVpcSubnet,
    VVpcProfile,
    VIpBlock,
    VHealth,
    VMetaData,
}

pub const ALL: [Sheet; 41] = [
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
    Sheet::VHostGpu,
    Sheet::VVmGpu,
    Sheet::VHostDisk,
    Sheet::VSupervisor,
    Sheet::VSupervisorNet,
    Sheet::VSupervisorService,
    Sheet::VNamespace,
    Sheet::VVmClass,
    Sheet::VZone,
    Sheet::VNsxProject,
    Sheet::VVpc,
    Sheet::VVpcSubnet,
    Sheet::VVpcProfile,
    Sheet::VIpBlock,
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
            Sheet::VHostGpu => "vHostGPU",
            Sheet::VVmGpu => "vVMGPU",
            Sheet::VHostDisk => "vHostDisk",
            Sheet::VSupervisor => "vSupervisor",
            Sheet::VSupervisorNet => "vSupervisorNet",
            Sheet::VSupervisorService => "vSupervisorService",
            Sheet::VNamespace => "vNamespace",
            Sheet::VVmClass => "vVMClass",
            Sheet::VZone => "vZone",
            Sheet::VNsxProject => "vNSXProject",
            Sheet::VVpc => "vVPC",
            Sheet::VVpcSubnet => "vVPCSubnet",
            Sheet::VVpcProfile => "vVPCProfile",
            Sheet::VIpBlock => "vIPBlock",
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
                "Cores per CPU", "# Cores", "CPU usage %", "# Memory", "Memory Tiering Type", "Memory Tier NVMe MiB",
                "Memory Tier NVMe %", "Persistent Memory MiB", "Memory usage %", "Console",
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
            "WakeOn", "Model", "Vendor", "VID", "DID", "SVID", "SSID", "VI SDK Server", "VI SDK UUID",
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
        Sheet::VHostGpu => {
            let mut h = v(&[
                "Host", "Datacenter", "Cluster", "PCI", "Model", "Vendor", "VID", "DID", "SVID", "SSID", "Graphics type",
                "Configured type", "Memory MiB", "Passthrough capable", "Passthrough enabled", "Passthrough active", "SR-IOV VFs",
                "# VMs", "VMs", "Assignment policy", "Host vGPU profiles",
            ]);
            h.extend(sdk());
            h
        }
        Sheet::VVmGpu => {
            let mut h = v(&VM_HEAD);
            h.extend(v(&[
                "Device", "Type", "vGPU profile", "Model", "Vendor", "VID", "DID", "PCI", "Custom label", "vMotion supported",
                "3D renderer", "Graphics memory MiB",
            ]));
            h.extend(vm_tail(d, false, false));
            h
        }
        Sheet::VHostDisk => {
            let mut h = v(&[
                "Host", "Datacenter", "Cluster", "Device", "Display name", "NVMe", "Local", "SSD", "Transport", "Adapter",
                "Adapter model", "Driver", "Vendor", "Model", "Revision", "Serial #", "Capacity MiB", "Block size",
                "Oper. State", "Partitions", "Used by", "Datastores", "vSAN", "Memory tier",
            ]);
            h.extend(sdk());
            h
        }
        Sheet::VSupervisor => {
            let mut h = v(&[
                "Supervisor", "Supervisor ID", "Config status", "Kubernetes status", "Kubernetes version", "Available versions",
                "Last upgraded", "Clusters", "Datacenter", "Zones", "Size", "Network provider", "API endpoint",
                "API server management endpoint", "API server cluster endpoint", "API server DNS names", "API servers",
                "Control plane network", "Control plane IP mode", "Control plane starting IP", "Control plane IP count",
                "Control plane subnet mask", "Control plane gateway", "Control plane floating IP", "Control plane DNS servers",
                "Control plane DNS search domains", "Control plane NTP servers", "Workload DNS servers", "Workload NTP servers",
                "Primary workload network", "Workload networks", "Service CIDR", "Pod CIDRs", "Ingress CIDRs", "Egress CIDRs",
                "Namespace subnet prefix", "Routed mode", "Distributed switch", "NSX edge cluster", "NSX tier-0 gateway",
                "NSX project", "VPC connectivity profile", "Default private CIDRs", "Load balancers",
                "Control plane storage policy", "Ephemeral storage policy", "Image storage policy", "Default image registry",
                "Content libraries", "vSphere Pods", "Supervisor Services enabled", "CPU used MHz", "CPU capacity MHz",
                "Memory used MiB", "Memory capacity MiB", "Storage used MiB", "Storage capacity MiB", "Namespaces",
                "Supervisor Services", "Messages",
            ]);
            h.extend(sdk());
            h
        }
        Sheet::VSupervisorNet => {
            let mut h = v(&[
                "Supervisor", "Network", "Primary", "Network provider", "Port group", "IP mode", "Address ranges", "Subnet mask",
                "Gateway", "Namespace network CIDRs", "Ingress CIDRs", "Egress CIDRs", "NSX tier-0 gateway", "Subnet prefix length",
                "Routed mode", "Namespaces",
            ]);
            h.extend(sdk());
            h
        }
        Sheet::VSupervisorService => {
            let mut h = v(&[
                "Service", "Service ID", "State", "Description", "Versions", "Supervisor", "Installed version", "Desired version",
                "Config status",
            ]);
            h.extend(sdk());
            h
        }
        Sheet::VNamespace => {
            let mut h = v(&[
                "Namespace", "Supervisor", "Clusters", "Config status", "Description", "Self-service", "Creator", "CPU used MHz",
                "Memory used MiB", "Storage used MiB", "CPU limit MHz", "Memory limit MiB", "Storage limit MiB",
                "Storage policies", "VM classes", "Content libraries", "Zones", "Network provider", "Networks", "VPC",
                "VPC private CIDRs", "Default subnet size", "Access", "Messages",
            ]);
            h.extend(sdk());
            h
        }
        Sheet::VVmClass => {
            let mut h = v(&[
                "VM class", "vCPUs", "Memory MiB", "CPU reservation %", "Memory reservation %", "vGPU profiles",
                "DirectPath I/O devices", "Namespaces", "VMs", "Config status", "Description",
            ]);
            h.extend(sdk());
            h
        }
        Sheet::VZone => {
            let mut h = v(&["Zone", "Description", "Clusters", "Supervisors", "Namespaces"]);
            h.extend(sdk());
            h
        }
        Sheet::VNsxProject => {
            let mut h = v(&[
                "Project", "Project ID", "Default", "Description", "NSX path", "External ID", "Gateways", "Edge clusters",
                "External IP blocks", "VPC connectivity profiles", "VPCs",
            ]);
            h.extend(sdk());
            h
        }
        Sheet::VVpc => {
            let mut h = v(&[
                "VPC", "VPC ID", "Project", "NSX path", "External ID", "VPC connectivity profile", "Private CIDRs", "Subnets",
                "Namespaces",
            ]);
            h.extend(sdk());
            h
        }
        Sheet::VVpcSubnet => {
            let mut h = v(&["Subnet", "Subnet ID", "External ID", "VPC", "VPC ID", "Project"]);
            h.extend(sdk());
            h
        }
        Sheet::VVpcProfile => {
            let mut h = v(&[
                "Profile", "Profile ID", "Project", "Default", "Description", "NSX path", "Transit gateway", "Network stack",
                "External IP blocks", "Private TGW IP blocks",
            ]);
            h.extend(sdk());
            h
        }
        Sheet::VIpBlock => {
            let mut h = v(&[
                "IP block", "Project", "Kind", "NSX path", "CIDRs", "Ranges", "Used IPs", "Available IPs", "Available ranges",
                "VPC connectivity profiles",
            ]);
            h.extend(sdk());
            h
        }
        Sheet::VHealth => v(&["Name", "Message", "Message type", "VI SDK Server", "VI SDK UUID"]),
        Sheet::VMetaData => v(&["VEAT-Collector major version", "VEAT-Collector version", "xlsx creation datetime", "Server"]),
    }
}

/// Workbook file name prefix: `VEAT-Collector_export_all_<source>_<YYYY-MM-DD_HH.MM.SS>`.
pub fn export_prefix() -> String {
    format!("{PRODUCT}_export_all_")
}

/// Cloud Director workbook file name prefix: `VEAT-Collector_vcd_export_<source>_<YYYY-MM-DD_HH.MM.SS>`.
pub fn vcd_export_prefix() -> String {
    format!("{PRODUCT}_vcd_export_")
}

/// VCF Operations workbook file name prefix: `VEAT-Collector_vcfops_export_<source>_<YYYY-MM-DD_HH.MM.SS>`.
pub fn vcfops_export_prefix() -> String {
    format!("{PRODUCT}_vcfops_export_")
}

/// Base name of a collection's workbook and CSV folder: prefix, the source (named like its
/// folder: the vCenter or Cloud Director, plus `_<port>` when not 443) and the time stamp.
/// Before 1.8.1 the source was not part of the name; both forms are recognised.
pub fn export_name(prefix: &str, source: &str, stamp: &str) -> String {
    format!("{prefix}{source}_{stamp}")
}
