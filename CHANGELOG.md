# Changelog

## 1.11.1 (2026-12-14)

Cloud Director fixes from a first run against two real Cloud Director 10.6.1 sites.

- **Large sites: organizations and everything under them were empty.** CloudAPI sends a
  `Link` response header per item; at 128 items per page a site with more than about 100
  organizations, users, edge gateways, external networks, edge clusters, firewall groups or
  tenants of a global role / rights bundle answers with more headers than the HTTP client
  takes (100), and the read failed with "error sending request". No organizations meant
  empty `vcdOrg`, `vcdOrgSettings`, per-organization users and roles, and no edge gateways
  meant empty NAT, firewall, static route, IPsec and load balancer sheets. CloudAPI lists are
  now read with 64 items per page, and a list whose page is too large for the client, or that
  Cloud Director answers with HTTP 500 (its own response-header limit: VDC groups and VM
  policies, Broadcom KB 384482), is read again with 32, 16 and then 8 per page. Same for the
  VCF Automation source.
- **VM disks:** Cloud Director's JSON puts a VM's VmSpecSection among its `section` entries
  (`VmSpecSectionType`), not as a field of its own: `vcdVMDisk` was empty and `vcdVM` lacked
  `Cores per socket`, `Disks` and `Disk MiB`. Both places are read now.
- Error messages name the cause instead of "error sending request for url (…)", e.g. "error
  sending request: message head is too large", "timed out", "cannot connect". A failed
  answer body or an answer that is not JSON is reported instead of being read as empty.

## 1.11.0 (2026-12-14)

As-built data for low-level design reports (VEAT 1.13.0 *As-built*).

- **Six new sources**, each with its own list, read-only account and workbook
  (`VEAT-Collector_<source>_export_<server>_<date>.xlsx`), on the command line (`--source`) and
  the web page (*Data Sources*, *New collection*, *Schedules*, *Test connections*):
  - `nsx` – NSX Manager: manager cluster and settings, compute managers, transport zones,
    uplink and transport node profiles, IP pools, host and edge transport nodes, edge clusters,
    tier-0/VRF and tier-1 gateways with interfaces, BGP neighbours and static routes, segments,
    projects, VPCs, subnets, transit gateways, external connections, IP blocks, connectivity
    profiles, distributed and gateway firewall, groups, NAT, certificates, licenses, role
    bindings, identity sources, open alarms (36 sheets).
  - `sddcm` – SDDC Manager: domains, clusters, cluster switches and port groups, hosts, network
    pools, vCenters, NSX clusters, edge clusters, AVNs, DNS/NTP/proxy/depot/backup, certificate
    authorities, certificates, releases, cluster images, users (19 sheets).
  - `vcfa` – VCF Automation 9 provider: organizations, regions, zones, Supervisors, region
    quotas and namespaces, storage policies and classes, VM classes, provider gateways, IP
    spaces, edge clusters, content libraries, vCenters, NSX Managers, identity providers (19).
  - `avi` – Avi Load Balancer: controller cluster, clouds, SE groups, Service Engines, virtual
    services and VIPs, pools, networks, IPAM/DNS, VRFs, certificates, auth profiles, licenses (15).
  - `recovery` – VCF Protection and Recovery (Site Recovery Manager and vSphere Replication REST
    gateways): pairings, protection groups and VMs, recovery plans, mappings, array managers,
    replications (10).
  - `logs` – VCF Operations for logs: VIPs, NTP, auth providers, vCenter integrations, VCF
    Operations integration, forwarders, licenses, content packs, agent and user groups (11).
  Each workbook ends with a Health sheet (findings with a severity) and MetaData. Every answer
  is filtered before use: passwords, private keys, tokens and passphrases are dropped, license
  keys masked to their last group. `--anonymize` covers host names and addresses, protected and
  replicated VMs and Avi pool members.
- **vCenter: 16 configuration sheets** before vHealth: `vClusterConfig`, `vClusterRule`,
  `vClusterGroup`, `vClusterImage` (vLCM), `vDSConfig`, `vDSTraffic`, `vHostConfig`,
  `vVmkService`, `vNicNeighbor` (LLDP/CDP), `vSanCluster` (vSAN management API), `vStoragePolicy`
  (storage policy API), `vCenterConfig`, `vCenterNode`, `vRole`, `vPermission`, `vDNS`.
  `--exclude-configuration` (web: *Configuration sheets*) leaves them out. vHealth adds vSAN
  health, vLCM compliance and DNS mismatches.
- **VCF Operations: six sheets more** – `vcfopsCollector`, `vcfopsSolution`, `vcfopsLicense`
  (keys masked), `vcfopsAuthSource`, `vcfopsOutbound` (secret settings dropped), `vcfopsPolicy`.
- `layout --json` and `layout --all` print the workbook layouts as JSON with column types (what
  VEAT generates its schema from); `layout --source <any source>` lists any workbook.
- `--cert-warn-days` now also sets the window for vCenter host and appliance certificates and
  the NSX, SDDC Manager and Avi certificates (it was VCF Operations only).
- Fix: a server closing a connection during a request could end a collection silently (the
  process exited on SIGPIPE). The default SIGPIPE action is now kept only for the commands that
  just print (`template`, `layout`, `keygen`, `compare`).
- `source/tests/mock/mockapi.py`: synthetic REST mocks of the six new products (development).

## 1.10.2 (2026-12-13)

VCF Operations source: component nodes without Fleet Lifecycle.

- **`vcfopsComponentNode` is filled from VCF Operations when Fleet Lifecycle does not list
  the nodes.** Read now (with only the properties the sheet needs): VCF Operations' own
  analytics nodes and cloud proxies, NSX Manager nodes, Avi Load Balancer controllers, and the
  nodes of each VCF Services Runtime cluster (from the VCF Management Services adapter; a stale
  copy without a node UUID gives way to the real one). Fleet Lifecycle's node lists come
  first; a VCF Operations node with the same FQDN, IP address or name is not listed twice.
  New columns: Domain, Cluster, Health and Source.
- **`vcfopsComponent`:** the Avi Load Balancer controller cluster is listed (version, state,
  health; instance and domain from the NSX Manager and SDDC Manager its adapter names), and
  `Nodes` counts the nodes VCF Operations knows when Fleet Lifecycle gives none (empty, not 0,
  when nothing is known).
- **`vcfopsSite`:** `Fleet components` and `Instance components` count every component in
  `vcfopsComponent` (1.10.1 counted only Fleet Lifecycle's list, so 0 when it failed; ESX
  hosts stay in `ESX hosts`); new column `Component nodes`.
- `vcfopsReleaseVersion` still comes from Fleet Lifecycle only: neither VCF Operations' API
  nor its adapters hold the component versions of each VCF release.

## 1.10.1 (2026-12-13)

VCF Operations source, matched to a real VCF Operations 9.1.1.

- **VCF integrations are found by asking VCF Operations.** 1.10.0 guessed the adapter type
  and could pick the Infrastructure Management adapters, which VCF Operations refuses as VCF
  integrations ("Only VCF integration account operation is allowed"): no domains, and wrong
  instances. The collector now asks `GET /api/integrations/vcf/{id}` for each instance of the
  VMware Cloud Foundation adapter (each adapter instance when that type is not there) and
  keeps the ones VCF Operations accepts.
- **The fleet comes from VCF Operations' own inventory, so it is filled when Fleet Lifecycle
  does not answer.** Read now: every adapter instance, the resources and properties of the VCF
  integration, Infrastructure Health, Infrastructure Management, VCF Management Services,
  Real-time Metrics and Configuration Management adapters, the parts of each management
  service, and the ESX hosts of the vCenter adapters (ten properties each).
  - `vcfopsInstance`: one row per SDDC Manager, with the VCF version, health, management
    vCenter, domains, workload domains and the VCF Services Runtime clusters (and their type).
  - `vcfopsDomain`: from the VCF integration's domains: type, vCenter and NSX Manager with
    their versions, principal storage, management SSO domain, clusters, ESX hosts and their
    versions, state in VCF and in VCF Operations, health, collection status.
  - `vcfopsComponent`: also the registered management services (with versions and
    certificates), the applications Infrastructure Health monitors (SDDC Manager, vCenter,
    NSX, vSAN, VCF Operations and its components, with versions and health) and every ESX
    host (version, cluster, state); new columns Domain, Cluster, Health and Source.
  - `vcfopsMgmtService`: the management services on each VCF Services Runtime cluster
    (Fleet Lifecycle, Software Depot, Salt RaaS, Log Management, SDDC Lifecycle, Salt Master,
    Identity Broker, Telemetry, Real-time Metrics, the runtime itself) with scope, instance,
    cluster and cluster type, health, collection status, their parts, version, registered
    endpoint and certificate (the runtime's own certificate from the cluster).
  - New sheet **`vcfopsAdapterInstance`**: what VCF Operations monitors and whether each
    adapter collects (target, instance, last collection, resources, metrics, message). The
    workbook has 19 sheets.
- **Fleet Lifecycle: one failing call no longer stops the rest.** Each list is read on its
  own; one warning names what failed and the cause Fleet Lifecycle gives (its `detail`), and
  `vcfopsSite` shows it under *Fleet Lifecycle errors*.
- `vcfopsHealth`: adapter instances that report a problem (for example "No route to host"),
  components red, orange or yellow in VCF Operations, ESX hosts not connected, in
  maintenance mode, red or orange.
- Certificates VCF Operations hands over as PEM folded onto one line are now read (subject
  and expiry of the registered services, and trusting the Fleet Lifecycle chain).
- A password account with expiry date 0 shows *No expiry date* (not 1970); properties that
  only mention a password, such as days until a password expires, are kept (values of
  password, secret and token properties are still never written).
- An unconfigured certificate authority no longer gives an empty row; endpoints whose base
  path has no leading slash are shown correctly.

## 1.10.0 (2026-12-13)

VCF Operations as a third data source.

- **`--source vcfops`** on `collect` and `check`: the list, in the same CSV format, holds
  VCF Operations instances (9.1 or later; earlier releases are refused with a message that
  says so). One VCF Operations account reads everything: a local account, or
  `SOURCE\user` for an account of an authentication source. Through it the collector also
  reads Fleet Lifecycle, using the token and certificate chain VCF Operations hands over,
  so no fleet, SDDC Manager or vCenter credentials are needed. Only `GET` requests and
  read-only queries are sent, besides opening and closing the session.
- **`VEAT-Collector_vcfops_export_<VCF Operations>_<date>.xlsx`**, 18 sheets (CSV files
  with `--csv`), each ending with a `VCF Operations` column:
  - fleet: `vcfopsSite` (VCF Operations and Fleet Lifecycle versions, target and
    available versions, counts), `vcfopsNodeService`, `vcfopsComponent` and
    `vcfopsComponentNode` (every deployed component, fleet and instance level, with
    version, size, deployment type, nodes, status and certificate expiry),
    `vcfopsReleaseVersion`;
  - instances and domains: `vcfopsInstance` (SDDC Lifecycle, management vCenter, VCF
    Services Runtime, depot, backups, VCF integration state), `vcfopsDomain` (management
    and workload domains with their certificate and password counts);
  - management services: `vcfopsMgmtService` (fleet-level and instance-level services such
    as Fleet Lifecycle, Salt, Log Management, License Server, Software Depot, SDDC
    Lifecycle, Identity Broker, Real-time Metrics and Telemetry, with the endpoint
    registered in VCF Operations and its certificate);
  - certificates: `vcfopsCertificate` (every fleet-managed certificate: appliance,
    instance, domain, subject, issuer, SANs, status, days to expire, expiry date,
    **Expiry state** Expired / Expiring / OK, auto renew and its failures; soonest first),
    `vcfopsCertAuthority`;
  - passwords: `vcfopsPassword` (every managed account: appliance, user, type, status,
    last changed, age, expiry, days to expire, **Expiry state**; soonest first; never the
    password), `vcfopsPasswordPolicy`, `vcfopsPolicyCompliance`, `vcfopsPolicyComponent`;
  - the VCF integration's inventory: `vcfopsInventory`, `vcfopsProperty`;
  - `vcfopsHealth` and `vcfopsMetaData`.
- **`--cert-warn-days`** (default 30) and **`--password-warn-days`** (default 14): the
  windows in which a certificate or password counts as Expiring.
- **Anonymization** follows the vCenter rules: ESX host names and addresses (in
  certificates and their SANs, password accounts, policy components, the inventory and
  the health sheet); appliance names are kept.
- `collection-summary.json` has `source: vcfops`, instances, domains, certificates and
  password accounts, and how many of them are expired or expiring. The summary table of
  the command line shows instances and certificates for VCF Operations.
- Never written: passwords, private keys, CA secrets, tokens, and VCF Operations
  identifiers and properties that hold a password or secret.

Web page:

- **VCF Operations** under *Source* on New collection and Schedules, and as what a list
  holds on Data Sources (with a VCF Operations CSV template). The vCenter-only options
  are hidden and an *Expiry warnings* section holds the two windows; the anonymization
  hint says what is replaced. Test connections, Runs, Schedules, Exports (instances and
  domains per folder; certificates and passwords with their expired and expiring counts
  on the folder page), Logs and Compare & layout (the VCF Operations workbook) know the
  new source. API: `GET /api/template?source=vcfops`; `/api/meta` and `/api/layout`
  carry `vcfops_sheets`; collection options gain `cert_warn_days` and
  `password_warn_days`.
- Messages that applied to every source no longer speak of vCenter only (the stop note,
  the empty-list error, the form hints).

VEAT does not import the VCF Operations workbook yet.

## 1.9.0 (2026-12-10)

Web page:

- **Logs.** A new page (Collections › Logs) lists the collector summaries
  (`veat-collector-summary_<date>.csv`, one per collection run) of every output folder:
  date, output folder, the vCenters or Cloud Directors of the run, how many were
  collected, size. Each can be viewed, downloaded or deleted; **Delete all summaries**
  removes them all. Exports and debug logs are never touched. The summaries no longer
  appear in the Exports folders. API: `GET /api/logs`, `POST /api/logs/delete`
  (`{"path": …}` or `{"all": true}`).
- **Exports.** The Exports top level and output folders no longer offer *Download latest
  export of N vCenters (ZIP)* or *Upload latest of N vCenters*, nor the latest run summary
  link. Each vCenter or Cloud Director folder keeps *Download latest export (ZIP)* and
  *Upload*.
- **Lists know their source.** Data Sources asks what a list holds when it is uploaded
  (vCenter Servers or VMware Cloud Director sites), shows it in a Source column, and can
  change it (*Change source*). New collection and Schedules offer only the lists of the
  source picked (Collect from a list selects its source), and collections, tests and
  schedules with a list of the other kind are refused with a clear message. Test
  connections tests a list as what it holds. A Cloud Director CSV template sits next to the
  vCenter one. Lists uploaded before 1.9.0 are recorded once: the source of the schedules
  that use them, else of their last collection or test, else Cloud Director when every
  user name ends in `@System`, otherwise vCenter. Changing a list's source, or replacing it
  with the other kind, is refused while a schedule uses it as it is.

The command line and the workbooks are unchanged.

## 1.8.1 (2026-12-10)

- **Export names carry their source.** The workbook and the CSV folder are now named
  `VEAT-Collector_export_all_<vCenter>_<date>.xlsx` and
  `VEAT-Collector_vcd_export_<Cloud Director>_<date>.xlsx` (the vCenter or Cloud Director
  named like its folder: the list's `fqdn`, or `ip`, plus `_<port>` when not 443), so a
  downloaded or uploaded file shows where it comes from. The CSV files inside keep their
  names (`VEAT-Collector_tab<sheet>.csv`) so that VEAT recognises each sheet. Exports
  written with the older names are still listed, downloaded, uploaded, kept or pruned by
  retention and deleted as before, mixed with the new ones in date order.
- **Web: "Data Sources".** The *vCenter lists* page is now *Data Sources* (under
  Configuration), as a list holds vCenter Servers or Cloud Director sites; its count column
  reads *Servers*. Related messages speak of a list rather than a vCenter list.

## 1.8.0 (2026-12-09)

VMware Cloud Director as a second data source.

- **`--source vcd`** on `collect` and `check` (default `vcenter`): the list, in the same
  CSV format, holds Cloud Director sites. One provider account of the System organization
  (`user` or `user@System`) reads the provider configuration and every tenant; tenant
  accounts are refused with a clear message. The collector negotiates the API version
  (newest up to 40.0; Cloud Director 10.0 and later, IP Spaces from 10.4) and only sends
  `GET` requests besides opening and closing its session.
- **`VEAT-Collector_vcd_export_<date>.xlsx`**, 48 sheets (CSV files with `--csv`):
  - provider: `vcdSite`, `vcdCell`, `vcdVCenter`, `vcdNsxManager`, `vcdProviderVdc`,
    `vcdPvdcStoragePolicy`, `vcdHost`, `vcdDatastore`, `vcdNetworkPool`,
    `vcdExternalNetwork`, `vcdIpSpace`, `vcdEdgeCluster`, `vcdComputePolicy`,
    `vcdGlobalRole`, `vcdRightsBundle`, `vcdCertificate`, `vcdPlugin`, `vcdSettings`;
  - tenants: `vcdOrg`, `vcdOrgSettings`, `vcdOrgVdc`, `vcdVdcStoragePolicy`,
    `vcdVdcComputePolicy`, `vcdVdcGroup`, `vcdEdgeGateway`, `vcdNatRule`,
    `vcdFirewallRule`, `vcdDfwRule`, `vcdFirewallGroup`, `vcdAppPortProfile`,
    `vcdIpsecVpn`, `vcdStaticRoute`, `vcdLbVirtualService`, `vcdLbPool`, `vcdOrgNetwork`,
    `vcdVApp`, `vcdVM`, `vcdVMNic`, `vcdVMDisk`, `vcdCatalog`, `vcdVAppTemplate`,
    `vcdMedia`, `vcdNamedDisk`, `vcdUser`, `vcdGroup`, `vcdRole`;
  - `vcdHealth` (cells, vCenters, hosts, datastores, storage policies, org VDCs, edge
    gateways, networks, VMs, leases, certificates) and `vcdMetaData`.
  Every sheet ends with `VCD Server`. Passwords, pre-shared keys, secrets, keys, tokens
  and user e-mail addresses are never written.
- Anonymization follows the vCenter rules: VM names, VM IP addresses, ESX host names and
  addresses; organization, VDC, network and user names are kept.
- Parallel collection, certificates, proxy, time zone, CSV, uploads, retention and
  deleting work as for vCenter; `collection-summary.json` records `source: vcd`,
  organizations and org VDCs. A rights gap gives one warning naming the APIs (`ok-with-warnings`).
- Web: a **Source** field on *New collection*, *Test connections* and *Schedules*
  (vCenter-only options are hidden for Cloud Director); Cloud Director folders are
  labelled on Exports and Runs; *Compare & layout* lists both workbooks.
- `veat-collector layout --source vcd` prints the Cloud Director columns;
  `docs/WORKBOOK-LAYOUT.md` describes them. New template `examples/vcd.csv`.
- VEAT does not import the Cloud Director workbook yet. The vCenter workbook is unchanged
  (41 sheets, same columns).

## 1.7.0 (2026-12-09)

Host storage devices, for VEAT's NVMe memory tiering assessment.

- **vHostDisk** (new sheet): every local disk and every NVMe device of every host — device,
  display name, NVMe, local, SSD, transport (PCIe, Block, SAS, TCP, RDMA, Fibre Channel …),
  adapter with its model and driver, vendor, model, revision, serial number, capacity,
  block size, operational state, number of partitions, what uses it (`Free`, `vSAN`,
  `VMFS`, `Memory tier`, `ESX system`, `VFFS`, `Other partitions`), the VMFS datastores on
  it, the vSAN role (OSA cache / capacity, ESA) and whether it holds an NVMe memory tier
  partition. SAN LUNs are not listed.
- **vHost**: `Memory Tier NVMe MiB`, `Memory Tier NVMe %` (`Mem.TierNvmePct`, ESX 8.0 U3 and
  later) and `Persistent Memory MiB`, after `Memory Tiering Type`. VEAT ignores columns it
  does not know; `compare` lists them as collector additions.
- Partitions are read with `RetrieveDiskPartitionInfo` (System.Read, one call per host, eight
  hosts at a time); if a host's partitions cannot be read, its `Used by` stays empty and the
  run logs a warning. Two host properties more (`configManager.storageSystem` and the
  `Mem.TierNvmePct` setting); the Read-only role is still enough.
- 41 sheets in all. `compare` reports vHostDisk as a collector-only sheet.

## 1.6.1 (2026-12-09)

- **About** page on the web (Administration › About): version, "VEAT Collector is Designed
  and Maintained by (Abdullah)²" with the AA2 picture (served unchanged at 96 × 96), and a
  link to the third-party licenses. Nothing else changes: collection, workbook and command
  line are as in 1.6.0.

## 1.6.0 (2026-12-08)

GPUs as a new category, and the physical NIC model.

- **vHostGPU** (new sheet): every physical GPU of every host — PCI address, model, vendor,
  VID/DID/SVID/SSID, active and configured graphics type (Basic, Shared, Shared Direct,
  Direct), memory, passthrough capable/enabled/active, SR-IOV virtual functions, the VMs
  using it and their number, assignment policy and the host's vGPU profiles. NVIDIA, AMD
  and Intel display controllers and every host graphics device; management-controller VGA
  and virtual SVGA are left out, SR-IOV virtual functions are folded into their GPU.
- **vVMGPU** (new sheet): every GPU of every VM — vGPU (profile, vMotion support, the GPU
  it runs on), DirectPath I/O, Dynamic DirectPath I/O (allowed device, custom label,
  assigned address) and 3D graphics on the host GPU (vSGA: renderer, graphics memory),
  with the usual VM columns. DirectPath I/O devices that are not GPUs are not listed.
- **vNIC**: `Model`, `Vendor`, `VID`, `DID`, `SVID`, `SSID` of the physical adapter behind
  each vmnic (from the host's PCI devices), before the VI SDK columns. VEAT ignores columns
  it does not know, and `compare` lists them as collector additions, not differences.
- Always collected: four small host properties more (`config.graphicsInfo`,
  `config.graphicsConfig`, `config.pciPassthruInfo`, `config.sharedPassthruGpuTypes`,
  each only from the vSphere release that has it); nothing to enable, Read-only is enough.
- 40 sheets in all. `collection-summary.json` and the run summary CSV have a `gpus` count;
  the vCenter folder page on the web shows it. Host and VM names on the GPU sheets follow
  `--anonymize`.

## 1.5.0 (2026-12-07)

Retention, deleting exports, and no more complaints about accounts beyond Read-only.

- **Retention.** A schedule (or a single collection) can keep only the newest N collections
  of each vCenter (1-1000). After a vCenter is collected and uploaded, each older
  collection's ZIP is moved to the trash in the schedule's Box and Google Drive
  destinations (with its date folder when left empty), then its workbook and CSV folder are
  deleted locally. The summary and the debug log stay. Nothing is deleted when the
  collection or an upload failed; a destination that refuses (Box needs Editor, Google
  Drive Content manager) keeps that collection locally so the next run retries, and the run
  ends *Completed with errors*. Shown per vCenter in the run view, in the schedules list
  and in the debug log. Command line: `collect --keep N`; the summary CSV has a
  `retention` column.
- **Deleting exports.** On the Exports page: delete one collection (workbook and CSV folder
  together), every collection but the newest, or a whole vCenter folder, each after a
  confirmation that says uploaded copies stay. Refused while a collection or upload runs;
  permission problems are explained.
- **Any account that sees the inventory is collected.** Privileges beyond the Read-only
  role are logged, not judged: no warning, no refusal, no override needed. The
  *Allow write privileges* toggle is gone; `--allow-write-privileges` is still accepted
  and does nothing. `check` reports what the account sees.
- The debug log lines for uploads and retention use the same timestamps as the rest of
  the log.

## 1.4.0 (2026-12-06)

Uploads to Box or Google Drive, and scheduled collections.

- **Uploads.** Each collected vCenter goes up as one ZIP (workbook, CSV folder, collection
  summary and debug log of that collection) into a folder named after the collection date.
  The anonymization map never leaves the server.
  - Box: Custom App with server authentication (client credentials grant), as the app's
    service account or a managed user; direct upload up to 50 MB, chunked sessions above
    (SHA-1 per part and for the file); an existing file gets a new version.
  - Google Drive: service account key, destination folder in a Shared Drive; resumable
    upload in 8 MiB chunks that resumes after an interruption; an existing file is replaced.
  - Destinations on the new **Uploads** page (test, edit, delete; optional HTTPS proxy and
    extra CA bundle); secrets stored in `/var/lib/veat-collector/destinations.json` (0600)
    and never shown again.
  - On a collection or schedule (each vCenter uploaded as soon as it is collected), or
    with **Upload** on the Exports page. Upload results with links in the run view; a failed
    upload makes the run *Completed with errors*.
  - Command line: `collect --upload NAME`, `upload --to NAME PATH…`, `destinations
    [--test NAME]`. Exit code 2 when an upload failed.
- **Schedules.** Daily, weekly (chosen days) or monthly (a day or the last day) at a time in
  a chosen time zone, daylight saving handled. Every collection option plus uploads; next
  three run times shown while editing; run now, enable/disable; last result per schedule.
  A due schedule waits up to an hour for a running collection, then is skipped. Lists,
  CA bundles and destinations in use by a schedule cannot be deleted.
- Runs list and run view show the type (collection, connection test, upload), the schedule
  that started a run and the uploads.
- The run summary CSV has an `uploads` column.

## 1.3.0 (2026-12-06)

Supervisors and VPCs: the workbook now also holds what vCenter knows about vSphere
Supervisors and the NSX VPCs it shows. Everything comes from vCenter's own vSphere
Automation REST API; the collector does not sign in to any Supervisor or to NSX.

- Eleven new sheets between vFileInfo and vHealth (CSV files too with `--csv`):
  `vSupervisor`, `vSupervisorNet`, `vSupervisorService`, `vNamespace`, `vVMClass`, `vZone`,
  `vNSXProject`, `vVPC`, `vVPCSubnet`, `vVPCProfile`, `vIPBlock`. 38 sheets in all; see
  *Supervisors and VPCs* in the README and `docs/WORKBOOK-LAYOUT.md`.
- Works from vSphere 7.0 (Supervisor clusters, namespaces, VM classes, Supervisor Services),
  8.0 U1 (Supervisor summaries, topology, zones) and 9.0 (NSX projects, VPCs, subnets, VPC
  connectivity profiles, IP blocks). An API a release lacks leaves its sheet empty; an API
  the account may not read gives one warning.
- `--anonymize` also replaces Supervisor addresses: API endpoints, API server addresses and
  DNS names (`sv-<12 hex>`), control plane starting IP, gateway and floating IP. CIDRs, IP
  ranges and IP blocks are kept. The anonymization map lists them as `supervisor-endpoint`
  and `ip-address`.
- vHealth: Supervisors whose configuration status is not RUNNING or whose Kubernetes status
  is not READY, and vSphere Namespaces in ERROR.
- Tags, Supervisor and VPC reads share one REST session per vCenter.
- `compare` marks the Supervisor/VPC sheets as collector-only, not as differences.
- The workbook layout no longer carries a version number anywhere (program, workbook
  properties, web page, README, layout reference). The web page shows the sheet count.
- Each vCenter now needs about 50 open files (90 with `--csv`); the open-file check
  accounts for the new sheets.

## 1.2.0 (2026-12-05)

The program no longer names any other inventory tool: everything it writes and shows uses
"VEAT-Collector".

- Exports are named `VEAT-Collector_export_all_<date>.xlsx`, CSV files
  `VEAT-Collector_tab<sheet>.csv` in `VEAT-Collector_export_all_<date>_csv/`.
- vMetaData columns are `VEAT-Collector major version` / `VEAT-Collector version` and hold
  the collector's version; the workbook author is VEAT-Collector.
- Web page, command-line help, `compare` report ("reference" export), README, layout
  reference (now `docs/WORKBOOK-LAYOUT.md`), CSV template and this changelog reworded.
- `compare` skips vMetaData, which only names the program that wrote each file.
- Exports written by 1.0.0 and 1.1.0 keep their names and are still listed, marked as latest
  and included in the latest-export ZIP.
- VEAT 1.4.0 imports the workbook unchanged; it shows no tool version for these exports and
  does not recognise the new CSV file names inside a ZIP of CSV files.

## 1.1.0 (2026-12-05)

Web service.

- `veat-collector serve`: HTTPS web page in the VCF Operations (Clarity) look, installed
  as `veat-collector-web.service` (port 8443, account `veat-collector`, hardened unit).
  - Browse the exports, view logs and summaries, download single files, a folder as ZIP,
    or the latest export of every vCenter in one ZIP (streamed, no temporary copy).
  - Start collections with every `collect` option (and connection tests with `check`),
    follow progress and logs live, stop a run cleanly; run history.
  - Upload and manage vCenter lists (validated, passwords never shown or downloadable),
    CA certificates, the web certificate, the anonymization key and maps; compare with a
    reference export; browse the workbook layout.
  - One administrator (scrypt), sessions with idle and absolute timeouts, CSRF tokens,
    sign-in throttling, Content-Security-Policy; self-signed certificate created by the
    binary itself (no openssl).
- `web-password` and `web-cert` sub-commands; installer sets up the service, the account,
  the certificate, the password and the iptables rule (`--port`, `--no-web`,
  `--no-firewall`, `--cert-name`, `-y`); uninstaller removes them.
- `--timezone ZONE` (built-in time zone data); `--utc` kept.
- CSV files of a run now go to `<workbook name>_csv/`, next to the workbook of
  the same run (1.0.0: `csv/`, overwritten by every run); CSV folders are written as
  `.partial` and renamed when complete.
- The open-file limit is raised to the system maximum; when it is still too low for
  `--parallel`, fewer vCenters are collected at a time (with a warning) instead of
  failing. A vCenter whose collection fails unexpectedly is now named in the summary.
- Ctrl+C / SIGTERM stops a collection cleanly (sessions logged out, no partial files;
  exit code 130).
- In a shared (setgid) export folder, command-line runs keep files group-writable so the
  web service can add later runs to the same vCenter folders.
- Documentation: rebuilding needs Rust 1.88 or newer (1.0.0 said 1.85).

## 1.0.0 (2026-12-05)

First release.

- Collects vCenter inventory with the vSphere Web Services API (PropertyCollector bulk
  retrieval, container views, paged `RetrievePropertiesEx`) and writes one workbook per vCenter
  in the layout VEAT imports: 27 sheets, the layout's column order and names, custom attributes and
  vSphere tags (vSphere Automation API) as dynamic columns, native cell types.
- Up to 50 vCenters at the same time (`--parallel`), input from a CSV (fqdn, ip, username,
  password [, port]); one output directory per vCenter with the workbook, a debug log and
  `collection-summary.json`; a run summary CSV.
- Read-only enforcement: the account's effective privileges on the root folder are checked;
  anything beyond the Read-only role stops the collection unless `--allow-write-privileges`.
- TLS verified by default (`--ca-bundle` for the VMCA root, `--bypass-ssl-check` to skip),
  `ip` column to connect without DNS while keeping the FQDN for TLS.
- Anonymization of VM names, VM IPs, ESX host names and ESX IPs (`--anonymize`): HMAC-SHA256
  pseudonyms and prefix-preserving Crypto-PAn addresses; optional key file and private map.
- Optional `--csv` (one CSV file per sheet), `--get-file-info` (vFileInfo + zombie
  checks), `--exclude-tags`, `--exclude-custom-annotations`, `--utc`.
- `check` (connectivity, login, privileges), `compare` (layout/value diff against a reference
  export), `layout`, `template`, `keygen` sub-commands.
- Prebuilt x86_64 binary for glibc 2.17+ (all Photon OS releases), no OpenSSL; full source with
  vendored crates for offline rebuilds.
