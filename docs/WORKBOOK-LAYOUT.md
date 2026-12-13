# VEAT-Collector workbook layout

Generated from `veat-collector layout`. `<custom attributes>` and `<tag categories>` expand to one column per custom attribute / tag category present in the vCenter (none when excluded or absent). Sheets appear in this order; the file is named `VEAT-Collector_export_all_<vCenter>_YYYY-MM-DD_HH.MM.SS.xlsx` (with `--csv`, one `VEAT-Collector_tab<sheet>.csv` per sheet in `VEAT-Collector_export_all_<vCenter>_YYYY-MM-DD_HH.MM.SS_csv/`); `<vCenter>` is named like its folder, and names written before 1.8.1 have none. Header row bold, frozen header row and first column, auto-filter on every sheet; numbers, booleans and dates are native cells (dates formatted `yyyy/mm/dd hh:mm:ss`).

The inventory sheets (vInfo to vFileInfo, vHealth and vMetaData) are the layout VEAT imports: sheet names, column names, order, units and value conventions are fixed so that VEAT reads the workbook without changes. The GPU sheets (vHostGPU and vVMGPU, since 1.6.0) come from the hosts' PCI devices and graphics configuration and the VMs' devices; they are empty when there are no GPUs. vNIC has six columns more since 1.6.0 (adapter model, vendor and PCI IDs, before the VI SDK columns). vHostDisk (since 1.7.0) lists each host's local disks and NVMe devices, and vHost has three memory tiering columns more since 1.7.0 (after `Memory Tiering Type`). The Supervisor and VPC sheets (vSupervisor to vIPBlock, since 1.3.0) come from vCenter's vSphere Automation REST API; they are empty when the vCenter has no Supervisor or NSX VPCs, or is too old for the API (see each sheet). Importers that do not know them skip them.

A VMware Cloud Director collection (`--source vcd`, since 1.8.0) and a VCF Operations collection (`--source vcfops`, since 1.10.0) write different workbooks; they are described at the end, under *Cloud Director workbook* and *VCF Operations workbook*.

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

## Cloud Director workbook (since 1.8.0)

Generated from `veat-collector layout --source vcd`. A Cloud Director collection (`--source vcd`) writes `VEAT-Collector_vcd_export_<Cloud Director>_YYYY-MM-DD_HH.MM.SS.xlsx` with these 48 sheets in this order (with `--csv`, one `VEAT-Collector_tab<sheet>.csv` per sheet in `VEAT-Collector_vcd_export_<Cloud Director>_YYYY-MM-DD_HH.MM.SS_csv/`). Formatting is the same as the vCenter workbook. Every sheet ends with `VCD Server`, the Cloud Director name as typed in the list. Objects are named, not shown as URNs. Rows are sorted by their first three columns, except `vcdSettings`, `vcdOrgSettings`, `vcdNatRule`, `vcdFirewallRule` and `vcdDfwRule`, which keep Cloud Director's order. VEAT does not import this workbook yet.

Sizes are in MiB and frequencies in MHz, as Cloud Director reports them. Dates are in the collector's time zone. Fields that a Cloud Director release does not have stay empty.

### vcdSite

16 columns: `Site` · `Cloud Director version` · `API version` · `Cells` · `vCenters` · `NSX Managers` · `Provider VDCs` · `Organizations` · `Org VDCs` · `Edge gateways` · `Org VDC networks` · `vApps` · `VMs` · `Powered-on VMs` · `Collected as` · `VCD Server`

One row: the Cloud Director installation (site name from the provider session), its product version, the API version the collector used, and the number of objects of each kind it read. `Collected as` is the provider account.

### vcdCell

6 columns: `Name` · `Primary IP` · `Active` · `Version` · `Build date` · `VCD Server`

One row per cell (query service `cell`).

### vcdVCenter

25 columns: `Name` · `URL` · `Version` · `Enabled` · `Status` · `Listener state` · `Cluster health` · `Supported` · `Busy` · `Tenant scoped` · `Provider scoped` · `Clusters` · `VMs` · `Powered-on VMs` · `CPU total MHz` · `CPU reserved MHz` · `Memory total MiB` · `Memory reserved MiB` · `Disk MiB` · `Disk free MiB` · `Disk uncommitted MiB` · `NSX-V Manager` · `Proxy` · `UUID` · `VCD Server`

One row per vCenter Server attached to Cloud Director (query `virtualCenter`, with listener state and cluster health). Capacity figures are those Cloud Director reports.

### vcdNsxManager

7 columns: `Name` · `URL` · `Deployment type` · `Network provider scope` · `Description` · `Id` · `VCD Server`

One row per NSX Manager registered in Cloud Director.

### vcdProviderVdc

23 columns: `Name` · `Enabled` · `Status` · `vCenter` · `CPU allocation MHz` · `CPU limit MHz` · `CPU used MHz` · `Memory allocation MiB` · `Memory limit MiB` · `Memory used MiB` · `Storage allocation MiB` · `Storage limit MiB` · `Storage used MiB` · `Datastores` · `Storage policies` · `Resource pools` · `Org VDCs` · `Network provider` · `Compute provider scope` · `Kubernetes enabled` · `GPU enabled` · `Id` · `VCD Server`

One row per provider VDC (query `providerVdc` and the provider VDC itself): allocation, limit and use of CPU, memory and storage, its datastores, storage policies and resource pools by name, and its org VDCs.

### vcdPvdcStoragePolicy

14 columns: `Name` · `Provider VDC` · `Enabled` · `Total MiB` · `Used MiB` · `Allocated MiB` · `Provisioned MiB` · `Requested MiB` · `IOPS limiting` · `IOPS capacity` · `IOPS allocated` · `vCenter` · `Storage policy MoRef` · `VCD Server`

One row per storage policy of a provider VDC.

### vcdHost

11 columns: `Name` · `vCenter` · `Version` · `Connection state` · `Maintenance mode` · `Supported` · `Hung` · `Busy` · `VMs` · `State` · `VCD Server`

One row per ESX host prepared for Cloud Director (query `host`). `Name` is anonymized like an ESX host name.

### vcdDatastore

15 columns: `Name` · `vCenter` · `Type` · `Enabled` · `Capacity MiB` · `Used MiB` · `Free %` · `Provisioned MiB` · `Requested MiB` · `Provider VDCs` · `Datastore cluster` · `IOPS capacity` · `IOPS allocated` · `MoRef` · `VCD Server`

One row per datastore Cloud Director uses (query `datastore`). `Free %` is computed from capacity and use.

### vcdNetworkPool

10 columns: `Name` · `Type` · `Status` · `Promiscuous mode` · `Backings total` · `Backings used` · `Transport zone` · `Network provider` · `Description` · `VCD Server`

One row per network pool (Geneve, VLAN, port group or VXLAN backed).

### vcdExternalNetwork

15 columns: `Name` · `Backing type` · `Backing` · `Network provider` · `Gateway CIDR` · `IP ranges` · `DNS` · `Total IPs` · `Used IPs` · `Dedicated organization` · `Dedicated edge gateway` · `Using IP Spaces` · `Status` · `Description` · `VCD Server`

One row per external network (provider gateway or imported network): backing, gateway CIDRs and IP ranges, DNS, IP use and whether it uses IP Spaces.

### vcdIpSpace

17 columns: `Name` · `Type` · `Organization` · `Internal scopes` · `External scope` · `IP ranges` · `Default floating IP quota` · `Prefixes` · `Floating IPs total` · `Floating IPs allocated` · `Floating IPs used` · `Prefixes total` · `Prefixes allocated` · `Route advertisement` · `Status` · `Description` · `VCD Server`

One row per IP Space (Cloud Director 10.4 and later): type (public, shared or private), owning organization, internal and external scopes, ranges and prefixes, floating IP and prefix use.

### vcdEdgeCluster

12 columns: `Name` · `Nodes` · `Organizations` · `Edge gateways` · `Average CPU %` · `Average memory %` · `Deployment type` · `Node type` · `NSX Manager` · `Backing id` · `Description` · `VCD Server`

One row per NSX edge cluster known to Cloud Director, with its utilisation.

### vcdComputePolicy

20 columns: `Name` · `Type` · `Sizing only` · `vCPUs` · `Cores per socket` · `CPU speed MHz` · `Memory MiB` · `CPU reservation` · `Memory reservation` · `CPU limit MHz` · `Memory limit MiB` · `CPU shares` · `Memory shares` · `vGPU` · `vGPU profiles` · `Provider VDC policy` · `Auto-generated` · `Org VDCs` · `Description` · `VCD Server`

One row per VM sizing, placement or vGPU policy (`vdcComputePolicies` 2.0.0), with the org VDCs it is published to.

### vcdGlobalRole

7 columns: `Name` · `Read only` · `Published to all` · `Tenants` · `Bundle key` · `Description` · `VCD Server`

One row per global role, with the tenants it is published to (`Published to all` when every tenant).

### vcdRightsBundle

7 columns: `Name` · `Read only` · `Published to all` · `Tenants` · `Bundle key` · `Description` · `VCD Server`

One row per rights bundle, with the tenants it is published to.

### vcdCertificate

8 columns: `Alias` · `Subject` · `Issuer` · `Valid from` · `Valid until` · `Days left` · `Description` · `VCD Server`

One row per certificate in the provider certificate library: subject, issuer, validity and days left (computed when collected). Private keys are never read.

### vcdPlugin

10 columns: `Name` · `Vendor` · `Version` · `Enabled` · `Provider scoped` · `Tenant scoped` · `Status` · `License` · `Description` · `VCD Server`

One row per UI plug-in (`/cloudapi/extensions/ui`).

### vcdSettings

4 columns: `Area` · `Setting` · `Value` · `VCD Server`

One row per provider setting: general settings, LDAP settings and e-mail settings, flattened to `path.to.setting = value`, in the order Cloud Director returns them. Passwords, secrets, keys and tokens are left out.

### vcdOrg

29 columns: `Name` · `Display name` · `Enabled` · `Org VDCs` · `Catalogs` · `vApps` · `Running VMs` · `Users` · `Named disks` · `Can manage orgs` · `Can publish` · `Managed by` · `Classic tenant` · `Deployed VM quota` · `Stored VM quota` · `Can publish catalogs` · `Can publish externally` · `Can subscribe` · `vApp runtime lease (s)` · `vApp storage lease (s)` · `Power off at runtime lease expiry` · `Delete at storage lease expiry` · `Template storage lease (s)` · `LDAP mode` · `Account lockout` · `Invalid logins before lockout` · `Description` · `Id` · `VCD Server`

One row per organization (System excluded): counts, quotas and the general, lease, LDAP mode and lockout settings of `/api/admin/org/{id}`.

### vcdOrgSettings

5 columns: `Organization` · `Area` · `Setting` · `Value` · `VCD Server`

One row per setting of each organization, flattened like `vcdSettings`, in the order Cloud Director returns them. Passwords, secrets, keys and tokens are left out.

### vcdOrgVdc

43 columns: `Name` · `Organization` · `Enabled` · `Status` · `Allocation model` · `Provider VDC` · `vCenter` · `Network pool` · `Network provider` · `CPU allocation MHz` · `CPU limit MHz` · `CPU reserved MHz` · `CPU used MHz` · `CPU guaranteed %` · `vCPU speed MHz` · `Memory allocation MiB` · `Memory limit MiB` · `Memory reserved MiB` · `Memory used MiB` · `Memory guaranteed %` · `Storage limit MiB` · `Storage used MiB` · `Thin provisioning` · `Fast provisioning` · `Elastic` · `Include memory overhead` · `VM quota` · `NIC quota` · `Network quota` · `Networks` · `vApps` · `VMs` · `Running VMs` · `Templates` · `Media` · `Named disks` · `Storage policies` · `Default VM policy` · `vGPU enabled` · `Kubernetes policies` · `Description` · `Id` · `VCD Server`

One row per org VDC (query `adminOrgVdc` and `/api/admin/vdc/{id}`): allocation model (`Pay-As-You-Go`, `Allocation pool`, `Reservation pool`, `Flex`), CPU and memory allocation, limit, reservation, use and guarantee, storage limit and use, provisioning options, quotas, object counts, storage policies and the default VM policy.

### vcdVdcStoragePolicy

14 columns: `Name` · `Org VDC` · `Organization` · `Enabled` · `Default` · `Limit MiB` · `Used MiB` · `Used %` · `IOPS limit` · `IOPS allocated` · `Disk IOPS enabled` · `vCenter` · `Storage policy MoRef` · `VCD Server`

One row per storage policy of an org VDC: limit, use and `Used %`, IOPS settings, default policy.

### vcdVdcComputePolicy

7 columns: `VM policy` · `Type` · `Sizing only` · `Org VDC` · `Organization` · `Default` · `VCD Server`

One row per VM policy assigned to an org VDC; `Default` marks the org VDC's default policy.

### vcdVdcGroup

12 columns: `Name` · `Organization` · `Type` · `Status` · `Distributed firewall` · `Local egress` · `Universal networking` · `Network provider` · `Org VDCs` · `Org VDC count` · `Description` · `VCD Server`

One row per data center group (VDC group), local or universal, with its participating org VDCs and whether the distributed firewall is enabled.

### vcdEdgeGateway

30 columns: `Name` · `Organization` · `Owner` · `Owner type` · `Status` · `Uplink` · `Uplinks` · `Primary IP` · `Gateway CIDR` · `Allocated IPs` · `Used IPs` · `Using IP Spaces` · `Dedicated uplink` · `Distributed routing` · `Edge cluster` · `NSX Manager` · `Backing id` · `Org VDC networks` · `NAT rules` · `Firewall rules` · `IPsec tunnels` · `BGP` · `Local AS` · `BGP neighbors` · `DNS forwarder` · `DHCP forwarder` · `Load balancer` · `Description` · `Id` · `VCD Server`

One row per NSX-T edge gateway: owner (org VDC or VDC group), uplinks, primary IP and gateway CIDR, IP use, edge cluster, BGP (local AS and neighbor count), DNS and DHCP forwarders, load balancer, and the number of NAT rules, firewall rules and IPsec tunnels.

### vcdNatRule

18 columns: `Edge gateway` · `Organization` · `Name` · `Type` · `Enabled` · `External addresses` · `Internal addresses` · `External port` · `Internal port` · `Application` · `SNAT destination` · `Firewall match` · `Priority` · `Logging` · `System rule` · `Applied to` · `Description` · `VCD Server`

One row per NAT rule of an edge gateway, in the order the edge gateway returns them (priority shown in `Priority`).

### vcdFirewallRule

15 columns: `Edge gateway` · `Organization` · `Category` · `Order` · `Name` · `Enabled` · `Action` · `Direction` · `IP protocol` · `Sources` · `Destinations` · `Applications` · `Logging` · `Description` · `VCD Server`

One row per edge gateway firewall rule. `Category` is the section (`System`, `User`, `Default`) and `Order` the position in the evaluation order (system rules, then the tenant's rules, then the default rule); rows keep that order. Sources, destinations and applications show names; empty is `Any`.

### vcdDfwRule

14 columns: `VDC group` · `Order` · `Name` · `Enabled` · `Action` · `Direction` · `IP protocol` · `Sources` · `Destinations` · `Applications` · `Context profiles` · `Logging` · `Description` · `VCD Server`

One row per distributed firewall rule of a VDC group's default policy, in evaluation order (`Order`). Only VDC groups with the distributed firewall enabled have rules.

### vcdFirewallGroup

11 columns: `Name` · `Type` · `Owner` · `Organization` · `Edge gateway` · `IP addresses` · `Members` · `Network provider scope` · `Status` · `Description` · `VCD Server`

One row per firewall group (IP set, static group of networks or dynamic group of VMs), tenant or provider scoped.

### vcdAppPortProfile

6 columns: `Name` · `Scope` · `Organization` · `Ports` · `Description` · `VCD Server`

One row per application port profile, tenant and provider scoped (system profiles are left out).

### vcdIpsecVpn

16 columns: `Edge gateway` · `Organization` · `Name` · `Enabled` · `Local endpoint` · `Local ID` · `Local networks` · `Remote endpoint` · `Remote ID` · `Remote networks` · `Authentication` · `Initiation` · `Security profile` · `Logging` · `Description` · `VCD Server`

One row per IPsec tunnel of an edge gateway: endpoints, IDs, local and remote networks, authentication mode (pre-shared key or certificate; the key itself is never read), initiation mode and security profile.

### vcdStaticRoute

8 columns: `Edge gateway` · `Organization` · `Name` · `Network` · `Next hops` · `System owned` · `Description` · `VCD Server`

One row per static route of an edge gateway, with its next hops.

### vcdLbVirtualService

13 columns: `Edge gateway` · `Organization` · `Name` · `Enabled` · `Virtual IP` · `Ports` · `Application profile` · `Pool` · `Service engine group` · `Certificate` · `Health` · `Description` · `VCD Server`

One row per load balancer virtual service (NSX Advanced Load Balancer) of an edge gateway.

### vcdLbPool

12 columns: `Edge gateway` · `Organization` · `Name` · `Enabled` · `Algorithm` · `Default port` · `Members` · `Enabled members` · `Up members` · `Health` · `Description` · `VCD Server`

One row per load balancer pool of an edge gateway: algorithm, members and their state.

### vcdOrgNetwork

21 columns: `Name` · `Organization` · `Owner` · `Type` · `Connected to` · `Connection type` · `Gateway CIDR` · `IP ranges` · `DNS` · `DNS suffix` · `Total IPs` · `Used IPs` · `Shared` · `Status` · `Backing type` · `Backing` · `Parent network` · `Guest VLAN tagging` · `Description` · `Id` · `VCD Server`

One row per org VDC network (routed, isolated, imported or direct), owned by an org VDC or a VDC group: connection, gateway CIDR, IP ranges, DNS, IP use, sharing and backing.

### vcdVApp

16 columns: `Name` · `Organization` · `Org VDC` · `Status` · `Deployed` · `VMs` · `vCPUs` · `Memory MiB` · `Storage MiB` · `Owner` · `Created` · `Expired` · `Maintenance mode` · `Description` · `Id` · `VCD Server`

One row per vApp (query `adminVApp`): status, VM count and totals, owner, creation date, lease expiry.

### vcdVM

36 columns: `Name` · `Organization` · `Org VDC` · `vApp` · `Status` · `Deployed` · `Guest OS` · `Detected guest OS` · `vCPUs` · `Cores per socket` · `Memory MiB` · `Disks` · `Disk MiB` · `NICs` · `Primary IP` · `Network` · `Storage policy` · `Sizing policy` · `Placement policy` · `Policy compliant` · `vGPU policy` · `Hardware version` · `VMware Tools version` · `Firmware` · `TPM` · `Encrypted` · `Host` · `Datastore` · `vCenter` · `VM name in vCenter` · `MoRef` · `Created` · `Expired` · `Description` · `Id` · `VCD Server`

One row per VM (query `adminVM`, templates excluded), with the details of the VM itself: guest OS, CPU, memory, disk and NIC counts, primary IP, storage, sizing, placement and vGPU policies and compliance, hardware version, VMware Tools, firmware, TPM, encryption, ESX host, datastore and vCenter, and the VM's name in vCenter (`<name> (<uuid>)`). `Name`, `Primary IP`, `Host` and `VM name in vCenter` are anonymized with `--anonymize`.

### vcdVMNic

14 columns: `VM` · `Organization` · `Org VDC` · `vApp` · `NIC` · `Primary` · `Connected` · `Network` · `Adapter type` · `IP mode` · `IP address` · `External IP` · `MAC` · `VCD Server`

One row per NIC of a VM: network, adapter type, IP allocation mode, IP and external (NAT) IP, MAC. `VM`, `IP address` and `External IP` are anonymized with `--anonymize`.

### vcdVMDisk

16 columns: `VM` · `Organization` · `Org VDC` · `vApp` · `Disk` · `Size MiB` · `Controller` · `Bus` · `Unit` · `Thin` · `Storage policy` · `IOPS` · `Shareable` · `Encrypted` · `Named disk` · `VCD Server`

One row per virtual disk of a VM: size, controller (`IDE`, `BusLogic`, `LSI Logic Parallel`, `LSI Logic SAS`, `VMware Paravirtual`, `SATA`, `NVMe`), bus and unit, thin provisioning, storage policy, IOPS, named disk. `VM` is anonymized with `--anonymize`.

### vcdCatalog

10 columns: `Name` · `Organization` · `Owner` · `Published` · `Shared` · `Templates` · `Media` · `Local` · `Created` · `VCD Server`

One row per catalog: owner, publishing and sharing, numbers of templates and media.

### vcdVAppTemplate

13 columns: `Name` · `Organization` · `Catalog` · `Org VDC` · `Status` · `Storage policy` · `Owner` · `Gold master` · `Published` · `Expired` · `Created` · `Last updated` · `VCD Server`

One row per vApp template (query `adminVAppTemplate`).

### vcdMedia

11 columns: `Name` · `Organization` · `Catalog` · `Org VDC` · `Size MiB` · `Status` · `Storage policy` · `Owner` · `Media type` · `Created` · `VCD Server`

One row per media item (ISO or floppy image).

### vcdNamedDisk

17 columns: `Name` · `Organization` · `Org VDC` · `Size MiB` · `Storage policy` · `Bus type` · `Attached` · `Attached VMs` · `Shareable` · `Sharing type` · `Encrypted` · `Datastore` · `Owner` · `Status` · `IOPS limit` · `Description` · `VCD Server`

One row per named (independent) disk: size, storage policy, bus, attachment, sharing, encryption.

### vcdUser

13 columns: `Organization` · `User name` · `Full name` · `Enabled` · `Provider type` · `Roles` · `Role from group` · `Locked` · `Stranded` · `Deployed VM quota` · `Stored VM quota` · `Description` · `VCD Server`

One row per user of every organization (System included): roles, provider type (local, LDAP, SAML, OIDC), locked or stranded, quotas. E-mail addresses and passwords are not written.

### vcdGroup

6 columns: `Name` · `Organization` · `Role` · `Provider type` · `Read only` · `VCD Server`

One row per group imported into an organization (query `adminGroup`).

### vcdRole

6 columns: `Organization` · `Name` · `Read only` · `Bundle key` · `Description` · `VCD Server`

One row per role of every organization (System included).

### vcdHealth

5 columns: `Name` · `Kind` · `Organization` · `Message` · `VCD Server`

Computed by the collector: inactive cells; disabled vCenters, listener not connected, cluster health not green; hosts in maintenance mode, not connected or hung; datastores under 10 % free; storage policies at 90 % or more of their limit; disabled org VDCs; edge gateways and networks not realized; VMs not compliant with their VM policy or in a failed or unknown state; expired vApp and VM leases; certificates expired or expiring within 30 days. `Kind` names the object type.

### vcdMetaData

8 columns: `Cloud Director` · `Cloud Director version` · `API version` · `VEAT-Collector version` · `xlsx creation datetime` · `Time zone` · `Anonymized` · `VCD Server`

One row: the Cloud Director, its version, the API version, the collector version, creation time, time zone and whether the workbook is anonymized.

## VCF Operations workbook (since 1.10.0)

Generated from `veat-collector layout --source vcfops`. A VCF Operations collection (`--source vcfops`, VCF Operations 9.1 or later) writes `VEAT-Collector_vcfops_export_<VCF Operations>_YYYY-MM-DD_HH.MM.SS.xlsx` with these 19 sheets in this order (with `--csv`, one `VEAT-Collector_tab<sheet>.csv` per sheet in `VEAT-Collector_vcfops_export_<VCF Operations>_YYYY-MM-DD_HH.MM.SS_csv/`). Formatting is the same as the vCenter workbook. Every sheet ends with `VCF Operations`, its address as typed in the list (with `:<port>` when not 443). Rows are sorted by their first three columns, except `vcfopsCertificate` and `vcfopsPassword` (soonest expiry first), `vcfopsReleaseVersion` (Fleet Lifecycle's order) and `vcfopsMgmtService` (fleet-level services first, then instance-level, then the rest). VEAT does not import this workbook yet.

Dates are in the collector's time zone; days are whole days counted from the collection time. Fields that VCF Operations or Fleet Lifecycle does not report stay empty. Since 1.10.1 the instances, domains, components and management services come from VCF Operations' own inventory, and since 1.10.2 the component nodes too; Fleet Lifecycle adds its own columns and rows when it answers (`vcfopsReleaseVersion` and the SDDC Lifecycle columns of `vcfopsInstance` depend on it). Each Fleet Lifecycle list is read on its own; failures are named in one warning and on `vcfopsSite`.

### vcfopsSite

27 columns: `VCF Operations version` · `Node status` · `Fleet Lifecycle version` · `Fleet Lifecycle target version` · `Available target versions` · `Fleet Lifecycle up` · `Fleet Lifecycle address` · `Fleet Lifecycle errors` · `VCF integrations` · `Adapter instances` · `Adapter instances reporting a problem` · `VCF instances` · `Domains` · `Fleet components` · `Instance components` · `Component nodes` · `Management services` · `ESX hosts` · `Certificates` · `Expired certificates` · `Certificates expiring within 30 days` · `Password accounts` · `Expired passwords` · `Passwords expiring within 14 days` · `Password policies` · `Roles of the account` · `VCF Operations`

One row: VCF Operations (version, node status, the roles of the account), Fleet Lifecycle (version, target version, versions it can move to, whether it is up, its address, and the errors its reads answered with) and the number of VCF instances, domains, fleet and instance components (the rows of `vcfopsComponent` by scope, ESX hosts left out), component nodes, management services, ESX hosts, certificates, password accounts and password policies, with how many certificates and passwords are expired or expiring, how many VCF integrations and adapter instances there are and how many adapter instances report a problem. The two *expiring within* headers carry the windows of the run (`--cert-warn-days`, `--password-warn-days`).

### vcfopsNodeService

7 columns: `Service` · `Health` · `Details` · `Started` · `Uptime (hours)` · `Started by` · `VCF Operations`

One row per VCF Operations service of the node (`/api/deployment/node/services/info`): health, details, start time, uptime.

### vcfopsInstance

27 columns: `Instance` · `SDDC Manager` · `SDDC Manager UUID` · `VCF version` · `Health` · `Management vCenter` · `Domains` · `Workload domains` · `VCF Services Runtime` · `VCF integration` · `Integration collection` · `Integration message` · `Last collected` · `Resources collected` · `Primary` · `SDDC group` · `SDDC group FQDN` · `SDDC Lifecycle` · `Software depot` · `Lifecycle status` · `Full backup` · `Incremental backup` · `Backup retention` · `Backup storage` · `SDDC group certificate expires` · `Software depot certificate expires` · `VCF Operations`

One row per VCF instance, that is per SDDC Manager, joined from every source that knows it: the VCF integration (VCF Operations accepts the adapter instance at `/api/integrations/vcf/{id}`; its `VcfAdapterInstance` resource gives the VCF version), the VCF deployment Infrastructure Health monitors (health; else the SDDC Manager application's), the management domain's vCenter, the VCF Services Runtime clusters whose Management Services adapter names the SDDC Manager's UUID (with their cluster type), and Fleet Lifecycle's SDDC lifecycle service when it answers (primary, SDDC group, SDDC Lifecycle, depot, status, backup settings, SDDC group and depot certificate expiry). `Integration collection` is the VCF integration's collection status in VCF Operations.

### vcfopsDomain

22 columns: `Instance` · `Domain` · `Type` · `Domain ID` · `vCenter` · `NSX Manager` · `vCenter version` · `NSX version` · `Principal storage` · `Management SSO domain` · `Clusters` · `ESX hosts` · `ESX versions` · `State in VCF` · `State in VCF Operations` · `Health` · `Collection status` · `Certificates` · `Certificates expired or expiring` · `Password accounts` · `Passwords expired or expiring` · `VCF Operations`

One row per domain the VCF integration reports (`VCFDomain` resources): type, vCenter and NSX Manager (identifiers), their versions, principal storage, management SSO domain and the domain state in VCF (properties), the state VCF Operations gives it (`/api/integrations/vcf/{id}/domains`, joined by vCenter) and its health (Infrastructure Health `VCF_DOMAIN`, else the domain's own). Clusters, ESX hosts and ESX versions come from the hosts of that vCenter. Domains only the domains API knows (removed, not configured) follow. Certificates and password accounts are counted by domain ID (the SDDC Manager's and VCF Operations' own).

### vcfopsComponent

22 columns: `Scope` · `Instance` · `Domain` · `Cluster` · `Component` · `Version` · `Type` · `Deployment` · `Size` · `FQDN` · `Status` · `Health` · `Nodes` · `vCenter` · `VCF Services Runtime` · `Runtime cluster type` · `Import status` · `Certificate expires` · `Certificate days left` · `Component ID` · `Source` · `VCF Operations`

One row per deployed component. Fleet Lifecycle's list first (scope `FLEET` or `INSTANCE`, version, type, `OVA` or VCF Services Runtime deployment, size, status, nodes, vCenter, runtime cluster, import status, certificate), then what VCF Operations knows that Fleet Lifecycle did not list: the management services registered in VCF Operations (version and certificate), the applications Infrastructure Health monitors (SDDC Manager, vCenter, NSX Manager, vSAN, VCF Operations, logs, networks, automation; version from `APPLICATION|VERSION`, NSX also from its adapter, and health), the Avi Load Balancer controller clusters the Avi adapter reports (version, cluster state, health; instance and domain from the NSX Manager and SDDC Manager the adapter names) and the ESX hosts of the vCenter adapters (version, cluster, connection, maintenance and power state, health). `Instance` and `Domain` are found by address (SDDC Manager, a domain's vCenter or NSX Manager, a VCF Services Runtime cluster); `Source` says where the row comes from. `Nodes` is Fleet Lifecycle's node count, else the number of nodes VCF Operations knows for that component (empty when none).

### vcfopsComponentNode

14 columns: `Component` · `Node` · `Instance` · `Domain` · `Cluster` · `Node type` · `FQDN` · `IP address` · `Version` · `Size` · `Status` · `Health` · `Source` · `VCF Operations`

One row per node of each Fleet Lifecycle component (node type, FQDN, IP address, version, size and status), then the nodes VCF Operations knows that Fleet Lifecycle did not list (same FQDN, IP address or name counts as listed):

* VCF Operations' own analytics nodes and cloud proxies (`vC-Ops-Node`, `Cloud-Proxy`): address, build number, vCPUs; `Cluster` is the VCF Operations cluster.
* NSX Manager nodes (`ManagementNode`): FQDN, management IP, version, form factor, connectivity, whether it holds the VIP; `Cluster` is the manager cluster's address, `Instance` and `Domain` found by it.
* Avi Load Balancer controllers (`AviControllerNode`): IP address, role (leader, follower), version, node status; `Cluster` is the controller cluster's host name.
* VCF Services Runtime nodes (`vmsp-platform-node` of the VCF Management Services adapter): cluster, management or consumption cluster, vCPUs and memory; a stale copy without a node UUID gives way to the real one.

`Health` is VCF Operations' health of the node; `Source` says where the row comes from.

### vcfopsMgmtService

19 columns: `Scope` · `Instance` · `Service` · `Version` · `Type` · `VCF Services Runtime` · `Cluster type` · `Health` · `Collection status` · `Status` · `Parts` · `FQDN` · `Registered in VCF Operations` · `Endpoint` · `Certificate subject` · `Certificate expires` · `Certificate days left` · `Source` · `VCF Operations`

One row per management service the VCF Management Services adapter sees on a VCF Services Runtime cluster (Fleet Lifecycle, Software Depot, Salt RaaS and Log Management at fleet level; SDDC Lifecycle, Salt Master, Identity Broker, Telemetry, Real-time Metrics and the runtime itself at instance level): the cluster and its type, health and collection status in VCF Operations, the parts it is made of (its child resources: services and databases), the version and endpoint VCF Operations has registered for it (by type, on the same cluster when several) and Fleet Lifecycle's status and version when it answers. The runtime's certificate comes from the cluster's properties, the others from the registered endpoint. Fleet Lifecycle components on the runtime the adapter did not show, and registered services that run elsewhere (VCF Automation, logs and networks appliances, runtime identity services), follow.

### vcfopsReleaseVersion

6 columns: `VCF release` · `Component` · `Type` · `Lifecycle by` · `Versions` · `VCF Operations`

One row per VCF release and component that Fleet Lifecycle knows (`/v1/release-versions`), in Fleet Lifecycle's order: component type, who manages its lifecycle and the versions of that release. Empty when Fleet Lifecycle does not answer: neither VCF Operations' API nor its adapters hold this list.

### vcfopsCertificate

24 columns: `Appliance` · `Appliance FQDN` · `Instance` · `Domain` · `VCF component` · `Endpoint` · `Category` · `Purpose` · `Chain role` · `Issued to (CN)` · `Issued to` · `Issued by` · `SAN DNS` · `SAN IP` · `CA type` · `Status` · `Days to expire` · `Expires` · `Expiry state` · `Auto renew` · `Auto renew status` · `Auto renew failure` · `Management level` · `VCF Operations`

One row per certificate managed by the fleet (`/api/fleet-management/certificate-management/certificates/query`), sorted by days to expire (soonest first), then appliance and subject. `Days to expire` is VCF Operations' value, or counted from the expiry date. `Expiry state` is `Expired` (past), `Expiring` (within `--cert-warn-days`) or `OK`. `Auto renew failure` is the last renewal error, if any.

### vcfopsCertAuthority

14 columns: `Type` · `Server URL` · `Template` · `Authentication` · `Client certificate CN` · `Client certificate expires` · `Client certificate thumbprint` · `Common name` · `Organization` · `Organization unit` · `Locality` · `State` · `Country` · `VCF Operations`

One row per configured certificate authority for the fleet (Microsoft CA or OpenSSL CA): server URL, template, authentication type, client certificate (common name, expiry, thumbprint) and subject fields. Secrets, private keys and account user names are never written.

### vcfopsPassword

17 columns: `Appliance` · `Appliance FQDN` · `Instance` · `Domain` · `User` · `Account type` · `Credential type` · `Alias` · `Managed by` · `Cluster account` · `Status` · `Last changed` · `Password age (days)` · `Expires` · `Days to expire` · `Expiry state` · `VCF Operations`

One row per password account managed by the fleet (`/api/fleet-management/password-management/accounts/query`), sorted by days to expire (soonest first), then appliance and user. `Password age (days)` counts from the last change; `Expiry state` is `Expired` (past, or the account's status says so), `Expiring` (within `--password-warn-days`), `OK`, or `No expiry date` (VCF Operations gives none). The passwords themselves are never requested or written.

### vcfopsPasswordPolicy

17 columns: `Policy` · `Fleet-wide` · `Minimum length` · `Minimum lowercase` · `Minimum uppercase` · `Minimum numeric` · `Minimum special` · `Password history` · `Expiration (days)` · `Warning (days)` · `Lockout after failures` · `Lockout period (s)` · `Failure interval (s)` · `Created` · `Updated` · `Policy ID` · `VCF Operations`

One row per password policy: complexity, history, expiration and warning days, lockout. `Fleet-wide` shows whether it is a fleet-level policy.

### vcfopsPolicyCompliance

8 columns: `Level` · `Component group` · `FQDN` · `Policy` · `Compliance` · `Checked` · `Last task` · `VCF Operations`

One row per component group (fleet, management or instance level) and the policy applied to it: compliance and when it was last checked.

### vcfopsPolicyComponent

10 columns: `Component` · `Resource` · `FQDN` · `Resource type` · `Compliance` · `Checked` · `Clustered` · `Current constraints` · `Desired constraints` · `VCF Operations`

One row per component of a component group: resource, type, compliance, whether it is clustered, and its current and desired password constraints.

### vcfopsAdapterInstance

13 columns: `Adapter type` · `Name` · `Target` · `Instance` · `Collector` · `Last collected` · `Minutes since collection` · `Resources collected` · `Metrics collected` · `Message` · `Adapter kind` · `ID` · `VCF Operations`

One row per adapter instance in VCF Operations (`/api/adapters`): adapter type, name, the address it collects from (its host, URL, server or endpoint identifier), the VCF instance (by the SDDC Manager it names, or the vCenter, NSX Manager or SDDC Manager it collects from), collector, last collection and minutes since, resources and metrics collected, and the message it reports (an adapter that cannot reach its target says so here).

### vcfopsInventory

11 columns: `Resource kind` · `Name` · `Health` · `Health score` · `State` · `Collection status` · `Adapter instance` · `Identifiers` · `Adapter kind` · `Created` · `VCF Operations`

One row per resource of the VCF related adapters in VCF Operations (VMware Cloud Foundation, Infrastructure Health, Infrastructure Management, VCF Management Services, Real-time Metrics, Configuration Management): kind, name, health and health score, state, collection status, the adapter instance it comes from, and its identifiers (identifiers that hold a password are left out).

### vcfopsProperty

5 columns: `Resource kind` · `Resource` · `Property` · `Value` · `VCF Operations`

One row per property of those resources (`/api/resources/properties`), sorted by kind, resource and property. Properties that are or hold a password, secret or token (by the last part of their name) are left out; properties that only mention one, such as days until a password expires, are kept.

### vcfopsHealth

5 columns: `Name` · `Kind` · `Instance` · `Message` · `VCF Operations`

One row per finding: what it concerns, its kind, the instance and the message. See *VCF Operations* in the README for the checks.

### vcfopsMetaData

8 columns: `VCF Operations version` · `VEAT-Collector version` · `xlsx creation datetime` · `Time zone` · `Anonymized` · `Certificate warning (days)` · `Password warning (days)` · `VCF Operations`

One row: the VCF Operations version, the collector version, creation time, time zone, whether the workbook is anonymized, and the two warning windows of the run.
