# VEAT-Collector workbook layout (4.8.2)

Generated from `veat-collector layout`. `<custom attributes>` and `<tag categories>` expand to one column per custom attribute / tag category present in the vCenter (none when excluded or absent). Sheets appear in this order; the file is named `VEAT-Collector_export_all_YYYY-MM-DD_HH.MM.SS.xlsx` (with `--csv`, one `VEAT-Collector_tab<sheet>.csv` per sheet in `VEAT-Collector_export_all_YYYY-MM-DD_HH.MM.SS_csv/`). Header row bold, frozen header row and first column, auto-filter on every sheet; numbers, booleans and dates are native cells (dates formatted `yyyy/mm/dd hh:mm:ss`).

This is the 4.8.2 inventory layout that VEAT imports: sheet names, column names, order, units and value conventions are fixed so that VEAT reads the workbook without changes.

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

72 columns: `Host` · `Datacenter` · `Cluster` · `Config status` · `Compliance Check State` · `in Maintenance Mode` · `in Quarantine Mode` · `vSAN Fault Domain Name` · `CPU Model` · `Speed` · `HT Available` · `HT Active` · `# CPU` · `Cores per CPU` · `# Cores` · `CPU usage %` · `# Memory` · `Memory Tiering Type` · `Memory usage %` · `Console` · `# NICs` · `# HBAs` · `# VMs total` · `# VMs` · `VMs per Core` · `# vCPUs` · `vCPUs per Core` · `vRAM` · `VM Used memory` · `VM Memory Swapped` · `VM Memory Ballooned` · `VMotion support` · `Storage VMotion support` · `Current EVC` · `Max EVC` · `Assigned License(s)` · `ATS Heartbeat` · `ATS Locking` · `Current CPU power man. policy` · `Supported CPU power man.` · `Host Power Policy` · `ESX Version` · `Boot time` · `DNS Servers` · `DHCP` · `Domain` · `Domain List` · `DNS Search Order` · `NTP Server(s)` · `NTPD running` · `Time Zone` · `Time Zone Name` · `GMT Offset` · `Vendor` · `Model` · `Serial number` · `Service tag` · `OEM specific string` · `BIOS Vendor` · `BIOS Version` · `BIOS Date` · `Certificate Issuer` · `Certificate Start Date` · `Certificate Expiry Date` · `Certificate Status` · `Certificate Subject` · `Object ID` · `<custom attributes>` · `<tag categories>` · `UUID` · `VI SDK Server` · `VI SDK UUID`

`# VMs total` excludes templates; `# VMs`, `# vCPUs`, `vRAM`, `VM Used memory`, `VM Memory Swapped/Ballooned` count running VMs; per-core ratios rounded to 2 decimals. `ATS Heartbeat` / `ATS Locking` are the VMFS3 advanced settings (0/1). `Console` is 0 on ESXi. Certificate columns come from the host certificate manager. `Assigned License(s)` needs `Global.Licenses` (empty with the Read-only role).

## vHBA

13 columns: `Host` · `Datacenter` · `Cluster` · `Device` · `Type` · `Status` · `Bus` · `Pci` · `Driver` · `Model` · `WWN` · `VI SDK Server` · `VI SDK UUID`

`Type` uses readable labels (`Block SCSI`, `Fibre Channel`, `iSCSI`, `SAS` …). `WWN` = port WWN (FC) or iSCSI name.

## vNIC

14 columns: `Host` · `Datacenter` · `Cluster` · `Network Device` · `Driver` · `Speed` · `Duplex` · `MAC` · `Switch` · `Uplink port` · `PCI` · `WakeOn` · `VI SDK Server` · `VI SDK UUID`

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

## vHealth

5 columns: `Name` · `Message` · `Message type` · `VI SDK Server` · `VI SDK UUID`

Computed by the collector from 24 health checks (snapshots, CD-ROM/floppy connected, VMware Tools, guest disk and datastore free space, vCPUs per core, VMs per datastore, inconsistent folder names, consolidation, multipath state, NTP, SSH/ESXi shell, VM/host/cluster configuration issues, performance tips, certificate expiry, zombie files with --get-file-info). Thresholds are options (`--health-*`). Message wording may differ in detail from other tools that produce this layout.

## vMetaData

4 columns: `VEAT-Collector major version` · `VEAT-Collector version` · `xlsx creation datetime` · `Server`

The collector's version (e.g. `1.2` / `1.2.0`), the creation time and the server name. The workbook properties record VEAT-Collector as the author.
