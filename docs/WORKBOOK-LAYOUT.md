# VEAT-Collector workbook layout

Generated from `veat-collector layout`. `<custom attributes>` and `<tag categories>` expand to one column per custom attribute / tag category present in the vCenter (none when excluded or absent). Sheets appear in this order; the file is named `VEAT-Collector_export_all_YYYY-MM-DD_HH.MM.SS.xlsx` (with `--csv`, one `VEAT-Collector_tab<sheet>.csv` per sheet in `VEAT-Collector_export_all_YYYY-MM-DD_HH.MM.SS_csv/`). Header row bold, frozen header row and first column, auto-filter on every sheet; numbers, booleans and dates are native cells (dates formatted `yyyy/mm/dd hh:mm:ss`).

The inventory sheets (vInfo to vFileInfo, vHealth and vMetaData) are the layout VEAT imports: sheet names, column names, order, units and value conventions are fixed so that VEAT reads the workbook without changes. The GPU sheets (vHostGPU and vVMGPU, since 1.6.0) come from the hosts' PCI devices and graphics configuration and the VMs' devices; they are empty when there are no GPUs. vNIC has six columns more since 1.6.0 (adapter model, vendor and PCI IDs, before the VI SDK columns). vHostDisk (since 1.7.0) lists each host's local disks and NVMe devices, and vHost has three memory tiering columns more since 1.7.0 (after `Memory Tiering Type`). The Supervisor and VPC sheets (vSupervisor to vIPBlock, since 1.3.0) come from vCenter's vSphere Automation REST API; they are empty when the vCenter has no Supervisor or NSX VPCs, or is too old for the API (see each sheet). Importers that do not know them skip them.

## vInfo

92 columns: `VM` · `Powerstate` · `Template` · `SRM Placeholder` · `Config status` · `DNS Name` · `Connection state` · `Guest state` · `Heartbeat` · `Consolidation Needed` · `PowerOn` · `Suspended To Memory` · `Suspend time` · `Suspend Interval` · `Creation date` · `Change Version` · `CPUs` · `Overall Cpu Readiness` · `Memory` · `Active Memory` · `NICs` · `Disks` · `Total disk capacity MiB` · `Fixed Passthru HotPlug` · `min Required EVC Mode Key` · `Latency Sensitivity` · `Op Notification Timeout` · `EnableUUID` · `CBT` · `Primary IP Address` · `Network #1` · `Network #2` · `Network #3` · `Network #4` · `Network #5` · `Network #6` · `Network #7` · `Network #8` · `Num Monitors` · `Video Ram KiB` · `Resource pool` · `Folder ID` · `Folder` · `vApp` · `DAS protection` · `FT State` · `FT Role` · `FT Latency` · `FT Bandwidth` · `FT Sec. Latency` · `Vm Failover In Progress` · `Provisioned MiB` · `In Use MiB` · `Unshared MiB` · `HA Restart Priority` · `HA Isolation Response` · `HA VM Monitoring` · `Cluster rule(s)` · `Cluster rule name(s)` · `Boot Required` · `Boot delay` · `Boot retry delay` · `Boot retry enabled` · `Boot BIOS setup` · `Reboot PowerOff` · `EFI Secure boot` · `Firmware` · `HW version` · `HW upgrade status` · `HW upgrade policy` · `HW target` · `Path` · `Log directory` · `Snapshot directory` · `Suspend directory` · `Annotation` · `<custom attributes>` · `Datacenter` · `Cluster` · `Host` · `OS according to the configuration file` · `OS according to the VMware Tools` · `Customization Info` · `Guest Detailed Data` · `VM ID` · `SMBIOS UUID` · `VM UUID` · `VI SDK Server type` · `VI SDK API Version` · `<tag categories>` · `VI SDK Server` · `VI SDK UUID`

One row per VM, sorted by VM name. Dates in the collector's local time, or the zone given with `--timezone`. `HW version` is the number from `vmx-<n>`. `Resource pool` is the pool (or vApp) path without the datacenter's host folder, e.g. `/DC/Cluster/Resources/Pool`; `Folder` is rooted at the datacenter (`/DC`, `/DC/Sub`) and empty for VMs inside a vApp, like `Folder ID`. `Provisioned MiB` = committed + uncommitted, `In Use MiB` = committed (integer MiB). `EnableUUID` and `CBT` come from the VM's `disk.EnableUUID` / `ctkEnabled` settings and are empty when the VM does not set them. HA settings are the VM override or the cluster default (written even when HA is off); `DAS protection` is empty when HA is off. `Cluster rule(s)` lists VM-VM rules as `Affinity` / `Anti Affinity`. Custom attributes follow `Annotation`; tag categories follow `VI SDK API Version`.

## vCPU

31 columns: `VM` · `Powerstate` · `Template` · `SRM Placeholder` · `CPUs` · `Sockets` · `Cores p/s` · `Max` · `Overall` · `Level` · `Shares` · `Reservation` · `Entitlement` · `DRS Entitlement` · `Limit` · `Hot Add` · `Hot Remove` · `Numa Hotadd Exposed` · `Annotation` · `<custom attributes>` · `Datacenter` · `Cluster` · `Host` · `Folder` · `OS according to the configuration file` · `OS according to the VMware Tools` · `VM ID` · `VM UUID` · `<tag categories>` · `VI SDK Server` · `VI SDK UUID`

`Max`, `Overall`, `Entitlement`, `DRS Entitlement` are live values (MHz).

## vMemory

35 columns: `VM` · `Powerstate` · `Template` · `SRM Placeholder` · `Size MiB` · `Memory Reservation Locked To Max` · `Overhead` · `Max` · `Consumed` · `Consumed Overhead` · `Private` · `Shared` · `Swapped` · `Ballooned` · `Active` · `Entitlement` · `DRS Entitlement` · `Level` · `Shares` · `Reservation` · `Limit` · `Hot Add` · `Annotation` · `<custom attributes>` · `Datacenter` · `Cluster` · `Host` · `Folder` · `OS according to the configuration file` · `OS according to the VMware Tools` · `VM ID` · `VM UUID` · `<tag categories>` · `VI SDK Server` · `VI SDK UUID`

Live values in MiB from the VM quick statistics; `Overhead` converted from bytes.

## vDisk

42 columns: `VM` · `Powerstate` · `Template` · `SRM Placeholder` · `Disk` · `Disk Key` · `Disk UUID` · `Disk Path` · `Capacity MiB` · `Raw` · `Disk Mode` · `Sharing mode` · `Thin` · `Eagerly Scrub` · `Split` · `Write Through` · `Level` · `Shares` · `Reservation` · `Limit` · `Controller` · `Label` · `SCSI Unit #` · `Unit #` · `Shared Bus` · `Path` · `Raw LUN ID` · `Raw Comp. Mode` · `Internal Sort Column` · `Annotation` · `<custom attributes>` · `Datacenter` · `Cluster` · `Host` · `Folder` · `OS according to the configuration file` · `OS according to the VMware Tools` · `VM ID` · `VM UUID` · `<tag categories>` · `VI SDK Server` · `VI SDK UUID`

One row per virtual disk. `Disk Path` is the guest drive/mount (vSphere 7+ disk mappings). `Controller` is the controller kind (e.g. `VMware Paravirtual`, `LSI Logic SAS`), `Label` its label, `SCSI Unit #` the controller's unit, `Unit #` the disk's. `Internal Sort Column` = disk index (an internal helper column).

## vPartition

24 columns: `VM` · `Powerstate` · `Template` · `SRM Placeholder` · `Disk Key` · `Disk` · `Capacity MiB` · `Consumed MiB` · `Free MiB` · `Free %` · `Internal Sort Column` · `Annotation` · `<custom attributes>` · `Datacenter` · `Cluster` · `Host` · `Folder` · `OS according to the configuration file` · `OS according to the VMware Tools` · `VM ID` · `VM UUID` · `<tag categories>` · `VI SDK Server` · `VI SDK UUID`

Guest filesystems reported by VMware Tools (running VMs only). Integer MiB and %.

## vNetwork

29 columns: `VM` · `Powerstate` · `Template` · `SRM Placeholder` · `NIC label` · `Adapter` · `Network` · `Switch` · `Connected` · `Starts Connected` · `Mac Address` · `Type` · `IPv4 Address` · `IPv6 Address` · `Direct Path IO` · `Internal Sort Column` · `Annotation` · `<custom attributes>` · `Datacenter` · `Cluster` · `Host` · `Folder` · `OS according to the configuration file` · `OS according to the VMware Tools` · `VM ID` · `VM UUID` · `<tag categories>` · `VI SDK Server` · `VI SDK UUID`

One row per virtual NIC. Several addresses are joined with `, `. `Switch` is the vSwitch (standard) or distributed switch name.

## vCD

22 columns: `VM` · `Powerstate` · `Template` · `SRM Placeholder` · `Device Node` · `Connected` · `Starts Connected` · `Device Type` · `Annotation` · `<custom attributes>` · `Datacenter` · `Cluster` · `Host` · `Folder` · `OS according to the configuration file` · `OS according to the VMware Tools` · `VMRef` · `VM ID` · `VM UUID` · `<tag categories>` · `VI SDK Server` · `VI SDK UUID`

`Device Type` is vSphere's device summary (e.g. `Remote ATAPI`, `ISO [ds] file.iso`). `VMRef` = the VM's row index (an internal helper column).

## vUSB

27 columns: `VM` · `Powerstate` · `Template` · `SRM Placeholder` · `Device Node` · `Device Type` · `Connected` · `Family` · `Speed` · `EHCI enabled` · `Auto connect` · `Bus number` · `Unit number` · `Annotation` · `<custom attributes>` · `Datacenter` · `Cluster` · `Host` · `Folder` · `OS according to the configuration file` · `OS according to the VMware tools` · `VMRef` · `VM ID` · `VM UUID` · `<tag categories>` · `VI SDK Server` · `VI SDK UUID`

The OS column is spelled with a lower-case t on this sheet only (`OS according to the VMware tools`), as the layout requires.

## vSnapshot

23 columns: `VM` · `Powerstate` · `Name` · `Description` · `Date / time` · `Filename` · `Size MiB (vmsn)` · `Size MiB (total)` · `Quiesced` · `State` · `Annotation` · `<custom attributes>` · `Datacenter` · `Cluster` · `Host` · `Folder` · `OS according to the configuration file` · `OS according to the VMware Tools` · `VM ID` · `VM UUID` · `<tag categories>` · `VI SDK Server` · `VI SDK UUID`

`Size MiB (vmsn)` = state file; `Size MiB (total)` = the newest link of each disk chain when the snapshot was taken.

## vTools

31 columns: `VM` · `Powerstate` · `Template` · `SRM Placeholder` · `VM Version` · `Tools` · `Tools Version` · `Required Version` · `Upgradeable` · `Upgrade Policy` · `Sync time` · `App status` · `Heartbeat status` · `Kernel Crash state` · `Operation Ready` · `State change support` · `Interactive Guest` · `Annotation` · `<custom attributes>` · `Datacenter` · `Cluster` · `Host` · `Folder` · `OS according to the configuration file` · `OS according to the VMware Tools` · `VMRef` · `VM ID` · `VM UUID` · `<tag categories>` · `VI SDK Server` · `VI SDK UUID`

`VM Version` is the hardware version number; `Required Version` comes from the VM's `vmware.tools.requiredversion` setting (vSphere 8+). `Upgradeable` is `Yes` for a running VM whose Tools report `toolsOld`, else `No`.

## vSource

14 columns: `Name` · `OS type` · `API type` · `API version` · `Version` · `Patch level` · `Build` · `Fullname` · `Product name` · `Product version` · `Product line` · `Vendor` · `VI SDK Server` · `VI SDK UUID`

## vRP

50 columns: `Resource Pool name` · `Resource Pool path` · `Status` · `# VMs total` · `# VMs` · `# vCPUs` · `CPU limit` · `CPU overheadLimit` · `CPU reservation` · `CPU level` · `CPU shares` · `CPU expandableReservation` · `CPU maxUsage` · `CPU overallUsage` · `CPU reservationUsed` · `CPU reservationUsedForVm` · `CPU unreservedForPool` · `CPU unreservedForVm` · `Mem Configured` · `Mem limit` · `Mem overheadLimit` · `Mem reservation` · `Mem level` · `Mem shares` · `Mem expandableReservation` · `Mem maxUsage` · `Mem overallUsage` · `Mem reservationUsed` · `Mem reservationUsedForVm` · `Mem unreservedForPool` · `Mem unreservedForVm` · `QS overallCpuDemand` · `QS overallCpuUsage` · `QS staticCpuEntitlement` · `QS distributedCpuEntitlement` · `QS balloonedMemory` · `QS compressedMemory` · `QS consumedOverheadMemory` · `QS distributedMemoryEntitlement` · `QS guestMemoryUsage` · `QS hostMemoryUsage` · `QS overheadMemory` · `QS privateMemory` · `QS sharedMemory` · `QS staticMemoryEntitlement` · `QS swappedMemory` · `Object ID` · `<tag categories>` · `VI SDK Server` · `VI SDK UUID`

Every resource pool including each cluster's root `Resources`, then vApps. `# VMs` and `# vCPUs` count running VMs.

## vCluster

36 columns: `Name` · `Config status` · `OverallStatus` · `NumHosts` · `numEffectiveHosts` · `TotalCpu` · `NumCpuCores` · `NumCpuThreads` · `Effective Cpu` · `TotalMemory` · `Effective Memory` · `Num VMotions` · `HA enabled` · `Failover Level` · `AdmissionControlEnabled` · `Host monitoring` · `HB Datastore Candidate Policy` · `Isolation Response` · `Restart Priority` · `Cluster Settings` · `Max Failures` · `Max Failure Window` · `Failure Interval` · `Min Up Time` · `VM Monitoring` · `DRS enabled` · `DRS default VM behavior` · `DRS vmotion rate` · `DPM enabled` · `DPM default behavior` · `DPM Host Power Action Rate` · `Object ID` · `<custom attributes>` · `<tag categories>` · `VI SDK Server` · `VI SDK UUID`

`TotalMemory` in MiB. HA/DRS/DPM settings are written whether or not the feature is enabled.

## vHost

75 columns: `Host` · `Datacenter` · `Cluster` · `Config status` · `Compliance Check State` · `in Maintenance Mode` · `in Quarantine Mode` · `vSAN Fault Domain Name` · `CPU Model` · `Speed` · `HT Available` · `HT Active` · `# CPU` · `Cores per CPU` · `# Cores` · `CPU usage %` · `# Memory` · `Memory Tiering Type` · `Memory Tier NVMe MiB` · `Memory Tier NVMe %` · `Persistent Memory MiB` · `Memory usage %` · `Console` · `# NICs` · `# HBAs` · `# VMs total` · `# VMs` · `VMs per Core` · `# vCPUs` · `vCPUs per Core` · `vRAM` · `VM Used memory` · `VM Memory Swapped` · `VM Memory Ballooned` · `VMotion support` · `Storage VMotion support` · `Current EVC` · `Max EVC` · `Assigned License(s)` · `ATS Heartbeat` · `ATS Locking` · `Current CPU power man. policy` · `Supported CPU power man.` · `Host Power Policy` · `ESX Version` · `Boot time` · `DNS Servers` · `DHCP` · `Domain` · `Domain List` · `DNS Search Order` · `NTP Server(s)` · `NTPD running` · `Time Zone` · `Time Zone Name` · `GMT Offset` · `Vendor` · `Model` · `Serial number` · `Service tag` · `OEM specific string` · `BIOS Vendor` · `BIOS Version` · `BIOS Date` · `Certificate Issuer` · `Certificate Start Date` · `Certificate Expiry Date` · `Certificate Status` · `Certificate Subject` · `Object ID` · `<custom attributes>` · `<tag categories>` · `UUID` · `VI SDK Server` · `VI SDK UUID`

`# VMs total` excludes templates; `# VMs`, `# vCPUs`, `vRAM`, `VM Used memory`, `VM Memory Swapped/Ballooned` count running VMs; per-core ratios rounded to 2 decimals. `ATS Heartbeat` / `ATS Locking` are the VMFS3 advanced settings (0/1). `Console` is 0 on ESXi. Certificate columns come from the host certificate manager. `Assigned License(s)` needs `Global.Licenses` (empty with the Read-only role).


Since 1.7.0: `Memory Tier NVMe MiB` = the NVMe tiers in `hardware.memoryTierInfo` (0 when there is none), `Memory Tier NVMe %` = the host's `Mem.TierNvmePct` setting (hosts on ESX 8.0 Update 3 and later; empty otherwise), `Persistent Memory MiB` = `hardware.persistentMemoryInfo` (or the PMem tiers).
## vHBA

13 columns: `Host` · `Datacenter` · `Cluster` · `Device` · `Type` · `Status` · `Bus` · `Pci` · `Driver` · `Model` · `WWN` · `VI SDK Server` · `VI SDK UUID`

`Type` uses readable labels (`Block SCSI`, `Fibre Channel`, `iSCSI`, `SAS` …). `WWN` = port WWN (FC) or iSCSI name.

## vNIC

20 columns: `Host` · `Datacenter` · `Cluster` · `Network Device` · `Driver` · `Speed` · `Duplex` · `MAC` · `Switch` · `Uplink port` · `PCI` · `WakeOn` · `Model` · `Vendor` · `VID` · `DID` · `SVID` · `SSID` · `VI SDK Server` · `VI SDK UUID`

`Model`, `Vendor`, `VID`, `DID`, `SVID` and `SSID` (since 1.6.0) describe the physical adapter: the host PCI device at the NIC's `PCI` address. PCI IDs are four lower-case hex digits (as in the Broadcom Compatibility Guide); empty when the host does not list the device.

## vSwitch

23 columns: `Host` · `Datacenter` · `Cluster` · `Switch` · `# Ports` · `Free Ports` · `Promiscuous Mode` · `Mac Changes` · `Forged Transmits` · `Traffic Shaping` · `Width` · `Peak` · `Burst` · `Policy` · `Reverse Policy` · `Notify Switch` · `Rolling Order` · `Offload` · `TSO` · `Zero Copy Xmit` · `MTU` · `VI SDK Server` · `VI SDK UUID`

Shaping `Width`/`Peak` in Kbit/s and `Burst` in KB (as in the vSphere Client); 0 when not configured.

## vPort

22 columns: `Host` · `Datacenter` · `Cluster` · `Port Group` · `Switch` · `VLAN` · `Promiscuous Mode` · `Mac Changes` · `Forged Transmits` · `Traffic Shaping` · `Width` · `Peak` · `Burst` · `Policy` · `Reverse Policy` · `Notify Switch` · `Rolling Order` · `Offload` · `TSO` · `Zero Copy Xmit` · `VI SDK Server` · `VI SDK UUID`

## dvSwitch

31 columns: `Switch` · `Datacenter` · `Name` · `Vendor` · `Version` · `Description` · `Created` · `Host members` · `Max Ports` · `# Ports` · `# VMs` · `In Traffic Shaping` · `In Avg` · `In Peak` · `In Burst` · `Out Traffic Shaping` · `Out Avg` · `Out Peak` · `Out Burst` · `CDP Type` · `CDP Operation` · `LACP Name` · `LACP Mode` · `LACP Load Balance Alg.` · `Max MTU` · `Contact` · `Admin Name` · `Object ID` · `<tag categories>` · `VI SDK Server` · `VI SDK UUID`

`Contact` = contact details, `Admin Name` = the administrator's name.

## dvPort

42 columns: `Port` · `Switch` · `Type` · `# Ports` · `VLAN` · `Speed` · `Full Duplex` · `Blocked` · `Allow Promiscuous` · `Mac Changes` · `Active Uplink` · `Standby Uplink` · `Policy` · `Forged Transmits` · `In Traffic Shaping` · `In Avg` · `In Peak` · `In Burst` · `Out Traffic Shaping` · `Out Avg` · `Out Peak` · `Out Burst` · `Reverse Policy` · `Notify Switch` · `Rolling Order` · `Check Beacon` · `Live Port Moving` · `Check Duplex` · `Check Error %` · `Check Speed` · `Percentage` · `Block Override` · `Config Reset` · `Shaping Override` · `Vendor Config Override` · `Sec. Policy Override` · `Teaming Override` · `Vlan Override` · `Object ID` · `<tag categories>` · `VI SDK Server` · `VI SDK UUID`

One row per distributed port group. `VLAN`: VLAN id, `trunk <ranges>` or `pvlan <id>`; empty on uplink port groups.

## vSC_VMK

15 columns: `Host` · `Datacenter` · `Cluster` · `Port Group` · `Device` · `Mac Address` · `DHCP` · `IP Address` · `IP 6 Address` · `Subnet mask` · `Gateway` · `IP 6 Gateway` · `MTU` · `VI SDK Server` · `VI SDK UUID`

`Gateway` / `IP 6 Gateway` are the host's default gateways, repeated on every adapter.

## vDatastore

32 columns: `Name` · `Config status` · `Address` · `Accessible` · `Type` · `# VMs total` · `# VMs` · `Capacity MiB` · `Provisioned MiB` · `In Use MiB` · `Free MiB` · `Free %` · `SIOC enabled` · `SIOC Threshold` · `# Hosts` · `Hosts` · `Cluster name` · `Cluster capacity MiB` · `Cluster free space MiB` · `Block size` · `Max Blocks` · `# Extents` · `Major Version` · `Version` · `VMFS Upgradeable` · `MHA` · `URL` · `Object ID` · `<custom attributes>` · `<tag categories>` · `VI SDK Server` · `VI SDK UUID`

`Address`: VMFS extent devices (comma-separated) or NFS `server export`. `# VMs total` excludes templates. Integer MiB and %. `Block size` 0 when not VMFS.

## vMultiPath

35 columns: `Host` · `Cluster` · `Datacenter` · `Datastore` · `Disk` · `Display name` · `Policy` · `Oper. State` · `Path 1` · `Path 1 state` · `Path 2` · `Path 2 state` · `Path 3` · `Path 3 state` · `Path 4` · `Path 4 state` · `Path 5` · `Path 5 state` · `Path 6` · `Path 6 state` · `Path 7` · `Path 7 state` · `Path 8` · `Path 8 state` · `vStorage` · `Queue depth` · `Vendor` · `Model` · `Revision` · `Level` · `Serial #` · `UUID` · `Object ID` · `VI SDK Server` · `VI SDK UUID`

One row per host and LUN a datastore has an extent on; first eight paths. `Object ID` is the datastore.

## vLicense

10 columns: `Name` · `Key` · `Labels` · `Cost Unit` · `Total` · `Used` · `Expiration Date` · `Features` · `VI SDK Server` · `VI SDK UUID`

Needs `Global.Licenses`; empty with the Read-only role.

## vFileInfo

8 columns: `Friendly Path Name` · `File Name` · `File Type` · `File Size in bytes` · `Path` · `Internal Sort Column` · `VI SDK Server` · `VI SDK UUID`

Only with `--get-file-info` (needs `Datastore.Browse`). `Friendly Path Name` = `Path` = `[ds] folder/`, `Internal Sort Column` = path + file name, `File Type` = the vSphere FileInfo subclass.

## vHostGPU

23 columns: `Host` · `Datacenter` · `Cluster` · `PCI` · `Model` · `Vendor` · `VID` · `DID` · `SVID` · `SSID` · `Graphics type` · `Configured type` · `Memory MiB` · `Passthrough capable` · `Passthrough enabled` · `Passthrough active` · `SR-IOV VFs` · `# VMs` · `VMs` · `Assignment policy` · `Host vGPU profiles` · `VI SDK Server` · `VI SDK UUID`

Since 1.6.0. One row per physical GPU of a host, sorted by host and PCI address: display controllers from NVIDIA, AMD or Intel in `hardware.pciDevice`, and every device in the host's graphics information (`config.graphicsInfo`). Management-controller VGA (Matrox, ASPEED …) and virtual SVGA are left out. SR-IOV virtual functions (same IDs on the same bus) are folded into the GPU's row; `SR-IOV VFs` is the number the GPU reports when SR-IOV is enabled, else the functions found. `Graphics type` is the active mode from the graphics information (`Basic`, `Shared` = vSGA, `Shared Direct` = vGPU, `Direct`); `Configured type` the device's setting in `config.graphicsConfig` or the host default; both empty for a GPU that is only used for passthrough. `Memory MiB` from the graphics information. Passthrough columns from `config.pciPassthruInfo`. `VMs`: the VMs the graphics information lists on the GPU (shared graphics and vGPU, running VMs) plus the VMs holding it through DirectPath I/O (configured on that host) or Dynamic DirectPath I/O (running, assigned to it), sorted, `# VMs` their number. `Assignment policy` (`Performance` or `Consolidation`) and `Host vGPU profiles` (`config.sharedPassthruGpuTypes`, host-wide) only on graphics devices. With `--anonymize`, `Host` and `VMs` are pseudonymized.

## vVMGPU

29 columns: `VM` · `Powerstate` · `Template` · `SRM Placeholder` · `Device` · `Type` · `vGPU profile` · `Model` · `Vendor` · `VID` · `DID` · `PCI` · `Custom label` · `vMotion supported` · `3D renderer` · `Graphics memory MiB` · `Annotation` · `<custom attributes>` · `Datacenter` · `Cluster` · `Host` · `Folder` · `OS according to the configuration file` · `OS according to the VMware Tools` · `VM ID` · `VM UUID` · `<tag categories>` · `VI SDK Server` · `VI SDK UUID`

Since 1.6.0. One row per GPU device of a VM, in VM name order: PCI passthrough devices with a vGPU profile (`vGPU`), DirectPath I/O (`DirectPath I/O`; only when the device is a GPU of the VM's host, or an NVIDIA/AMD device) and Dynamic DirectPath I/O (`Dynamic DirectPath I/O`; when an allowed device is a known GPU model or NVIDIA/AMD), and a 3D video card that uses the host GPU (`Shared graphics (vSGA)`: renderer *Hardware*, or *Automatic* on a VM the host lists on a GPU, and no vGPU). `Model`, `Vendor`, `VID`, `DID` from the host GPU (vGPU: the GPU the host lists the VM on, so empty for a powered-off VM; DirectPath I/O: the backing's PCI address on the VM's host; Dynamic: the allowed device IDs). `PCI` = that address (Dynamic: the assigned address while running). `Custom label` for Dynamic DirectPath I/O, `vMotion supported` for vGPU, `3D renderer` and `Graphics memory MiB` for vSGA.

## vHostDisk

26 columns: `Host` · `Datacenter` · `Cluster` · `Device` · `Display name` · `NVMe` · `Local` · `SSD` · `Transport` · `Adapter` · `Adapter model` · `Driver` · `Vendor` · `Model` · `Revision` · `Serial #` · `Capacity MiB` · `Block size` · `Oper. State` · `Partitions` · `Used by` · `Datastores` · `vSAN` · `Memory tier` · `VI SDK Server` · `VI SDK UUID`

Since 1.7.0. One row per disk (`HostScsiDisk` in `config.storageDevice`) that is local (`localDisk`) or NVMe, sorted by host and device order; SAN LUNs are left out. `NVMe`: an NVMe adapter (`HostPcieHba`, `HostRdmaHba`, `HostTcpHba`, Fibre Channel with storage protocol NVMe), an `nvme*` driver, or the `t10.NVMe` naming. `Transport` from the NVMe controller (`PCIe`, `RDMA`, `TCP`, `Fibre Channel`) or the first path (`Block`, `SAS`, `Parallel SCSI`, `iSCSI` …). `Adapter`, `Adapter model` and `Driver` belong to the adapter of the first path. `Capacity MiB` = blocks × block size. `Partitions` from `HostStorageSystem.RetrieveDiskPartitionInfo` (System.Read). `Used by` lists `Memory tier` (partition type `B3676DDD-A38A-4CD6-B970-718D7F873811`), `vSAN`, `VMFS`, `ESX system` (boot banks, OSData, diagnostic), `VFFS` and `Other partitions`; `Free` = no partition and no datastore or vSAN use; empty when the partitions could not be read. `Datastores`: VMFS datastores with an extent on the device that are mounted on the host. `vSAN`: `OSA cache` / `OSA capacity` from the vSAN disk mappings, `ESA` (or `vSAN`) for a vSAN partition. `Memory tier`: the device holds an NVMe memory tier partition. With `--anonymize`, `Host` is pseudonymized.

## vSupervisor

62 columns: `Supervisor` · `Supervisor ID` · `Config status` · `Kubernetes status` · `Kubernetes version` · `Available versions` · `Last upgraded` · `Clusters` · `Datacenter` · `Zones` · `Size` · `Network provider` · `API endpoint` · `API server management endpoint` · `API server cluster endpoint` · `API server DNS names` · `API servers` · `Control plane network` · `Control plane IP mode` · `Control plane starting IP` · `Control plane IP count` · `Control plane subnet mask` · `Control plane gateway` · `Control plane floating IP` · `Control plane DNS servers` · `Control plane DNS search domains` · `Control plane NTP servers` · `Workload DNS servers` · `Workload NTP servers` · `Primary workload network` · `Workload networks` · `Service CIDR` · `Pod CIDRs` · `Ingress CIDRs` · `Egress CIDRs` · `Namespace subnet prefix` · `Routed mode` · `Distributed switch` · `NSX edge cluster` · `NSX tier-0 gateway` · `NSX project` · `VPC connectivity profile` · `Default private CIDRs` · `Load balancers` · `Control plane storage policy` · `Ephemeral storage policy` · `Image storage policy` · `Default image registry` · `Content libraries` · `vSphere Pods` · `Supervisor Services enabled` · `CPU used MHz` · `CPU capacity MHz` · `Memory used MiB` · `Memory capacity MiB` · `Storage used MiB` · `Storage capacity MiB` · `Namespaces` · `Supervisor Services` · `Messages` · `VI SDK Server` · `VI SDK UUID`

One row per Supervisor, sorted by name. vSphere 8.0 U1 and later list Supervisors (`supervisors/summaries`, with `topology` for the zones and clusters); on 7.0 each enabled cluster is a Supervisor and `Supervisor ID` is the cluster id. The configuration columns come from the Supervisor's (first) cluster (`namespace-management/clusters/{cluster}`), the version columns from `software/clusters/{cluster}`. Statistics are MHz and MiB as vCenter reports them. `API endpoint` is the 9.1 summary's endpoint. Lists are comma-separated; CIDRs are `address/prefix`, address ranges `first-last`. `Load balancers`: id, provider, virtual IP ranges and servers. `Supervisor Services`: installed services with their current version. `Messages`: Supervisor messages and conditions that are not met. With `--anonymize` the API endpoints, API server addresses and DNS names, control plane starting IP, gateway and floating IP are pseudonymized; CIDRs and ranges are not.

## vSupervisorNet

18 columns: `Supervisor` · `Network` · `Primary` · `Network provider` · `Port group` · `IP mode` · `Address ranges` · `Subnet mask` · `Gateway` · `Namespace network CIDRs` · `Ingress CIDRs` · `Egress CIDRs` · `NSX tier-0 gateway` · `Subnet prefix length` · `Routed mode` · `Namespaces` · `VI SDK Server` · `VI SDK UUID`

One row per workload network of a Supervisor (the primary network first): from the cluster configuration, or from `clusters/{cluster}/networks`.

## vSupervisorService

11 columns: `Service` · `Service ID` · `State` · `Description` · `Versions` · `Supervisor` · `Installed version` · `Desired version` · `Config status` · `VI SDK Server` · `VI SDK UUID`

One row per Supervisor Service and Supervisor it is installed on (from `supervisors/{id}/supervisor-services`, or `clusters/{cluster}/supervisor-services` before 8.0 U1); a registered service installed nowhere has one row with an empty `Supervisor`. `Versions` lists the registered versions.

## vNamespace

26 columns: `Namespace` · `Supervisor` · `Clusters` · `Config status` · `Description` · `Self-service` · `Creator` · `CPU used MHz` · `Memory used MiB` · `Storage used MiB` · `CPU limit MHz` · `Memory limit MiB` · `Storage limit MiB` · `Storage policies` · `VM classes` · `Content libraries` · `Zones` · `Network provider` · `Networks` · `VPC` · `VPC private CIDRs` · `Default subnet size` · `Access` · `Messages` · `VI SDK Server` · `VI SDK UUID`

One row per vSphere Namespace (`namespaces/instances/v2` on 8.0 U1 and later, `namespaces/instances` before). Limits are the namespace's resource quotas (empty = no limit). `Storage policies`: policy name and its limit. `Access`: subject@domain (role). `VPC` and `VPC private CIDRs` for namespaces on NSX VPC networking.

## vVMClass

13 columns: `VM class` · `vCPUs` · `Memory MiB` · `CPU reservation %` · `Memory reservation %` · `vGPU profiles` · `DirectPath I/O devices` · `Namespaces` · `VMs` · `Config status` · `Description` · `VI SDK Server` · `VI SDK UUID`

One row per VM class. Reservations in %. `DirectPath I/O devices`: custom label, or vendor:device id. `VMs` counts the VMs using the class.

## vZone

7 columns: `Zone` · `Description` · `Clusters` · `Supervisors` · `Namespaces` · `VI SDK Server` · `VI SDK UUID`

One row per vSphere Zone (8.0 U1 and later): clusters from the zone's cluster associations, Supervisors from their topology, namespaces from their zones.

## vNSXProject

13 columns: `Project` · `Project ID` · `Default` · `Description` · `NSX path` · `External ID` · `Gateways` · `Edge clusters` · `External IP blocks` · `VPC connectivity profiles` · `VPCs` · `VI SDK Server` · `VI SDK UUID`

vSphere 9.0 and later. The NSX projects vCenter shows, merged from the Supervisor networking view (`namespace-management/networks/nsx/projects`) and vCenter's network view (`vcenter/network/projects`, giving `External ID`). `External IP blocks`: name (CIDRs).

## vVPC

11 columns: `VPC` · `VPC ID` · `Project` · `NSX path` · `External ID` · `VPC connectivity profile` · `Private CIDRs` · `Subnets` · `Namespaces` · `VI SDK Server` · `VI SDK UUID`

One row per VPC per project, from the same two views. `Private CIDRs` as NSX reports them. `Namespaces` lists the vSphere Namespaces using the VPC.

## vVPCSubnet

8 columns: `Subnet` · `Subnet ID` · `External ID` · `VPC` · `VPC ID` · `Project` · `VI SDK Server` · `VI SDK UUID`

One row per VPC subnet that vCenter shows (`vcenter/network/projects/{project}/vpcs/{vpc}/subnets`): ids, names and the NSX path in `External ID`.

## vVPCProfile

12 columns: `Profile` · `Profile ID` · `Project` · `Default` · `Description` · `NSX path` · `Transit gateway` · `Network stack` · `External IP blocks` · `Private TGW IP blocks` · `VI SDK Server` · `VI SDK UUID`

One row per VPC connectivity profile. `Transit gateway` is the NSX path of the profile's transit gateway, `Network stack` its type (centralized or distributed). IP blocks as name (CIDRs).

## vIPBlock

12 columns: `IP block` · `Project` · `Kind` · `NSX path` · `CIDRs` · `Ranges` · `Used IPs` · `Available IPs` · `Available ranges` · `VPC connectivity profiles` · `VI SDK Server` · `VI SDK UUID`

One row per IP block per project and kind: the project's external IPv4 blocks and the external and private transit gateway blocks of its VPC connectivity profiles. `Ranges` and `Available ranges` as `first-last`. Used and available IP counts as NSX reports them.

## vHealth

5 columns: `Name` · `Message` · `Message type` · `VI SDK Server` · `VI SDK UUID`

Computed by the collector from 27 health checks (snapshots, CD-ROM/floppy connected, VMware Tools, guest disk and datastore free space, vCPUs per core, VMs per datastore, inconsistent folder names, consolidation, multipath state, NTP, SSH/ESXi shell, VM/host/cluster configuration issues, performance tips, certificate expiry, zombie files with --get-file-info, Supervisors not RUNNING or not READY, vSphere Namespaces in ERROR). Thresholds are options (`--health-*`). Message wording may differ in detail from other tools that produce this layout.

## vMetaData

4 columns: `VEAT-Collector major version` · `VEAT-Collector version` · `xlsx creation datetime` · `Server`

The collector's version (e.g. `1.3` / `1.3.0`), the creation time and the server name. The workbook properties record VEAT-Collector as the author.
