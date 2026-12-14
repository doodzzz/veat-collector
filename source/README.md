# VEAT Collector 1.11.1

Collects the inventory of up to 50 vCenter Servers at the same time and writes, for each
one, an **inventory workbook in the layout VEAT imports**
(`VEAT-Collector_export_all_<vCenter>_<date>.xlsx`). Written in Rust; one self-contained binary for
Photon OS (no Python, no OpenSSL, no Windows). Since 1.8.0 it also collects **VMware
Cloud Director**, since 1.10.0 **VCF Operations**, and since 1.11.0 **NSX Manager, SDDC
Manager, VCF Automation, Avi Load Balancer, VCF Protection and Recovery and VCF Operations for
logs**.

Since 1.11.0: **as-built data** for low-level design reports (VEAT 1.13.0's *As-built* page).
Six more sources, each with its own list and read-only account (`--source nsx`, `sddcm`,
`vcfa`, `avi`, `recovery`, `logs`, or *Source* on the web page), each written to its own
workbook (`VEAT-Collector_<source>_export_<server>_<date>.xlsx`): the NSX fabric, routing,
segments, VPC model and security; SDDC Manager's domains, clusters, switches, hosts and network
pools; VCF Automation's organizations, regions, quotas and networking; the Avi controller,
clouds, Service Engines and virtual services; Site Recovery protection groups, plans, mappings
and vSphere Replication; VCF Operations for logs integrations and forwarders. The vCenter
workbook gains 16 **configuration sheets** (cluster HA/DRS/EVC and rules, vLCM images,
distributed switch NIOC and LACP, host NTP/DNS/syslog/SSH/lockdown/TPM/certificate settings,
VMkernel services, LLDP/CDP neighbours, vSAN, storage policies, vCenter appliance settings and
topology, roles and permissions, DNS lookups; `--exclude-configuration` leaves them out), and the
VCF Operations workbook six (collectors, solutions, licenses, authentication sources, outbound
plugins, policies). Secrets are dropped from every answer, license keys masked. See *As-built
sources* and *vCenter configuration sheets* below.

Since 1.10.0: **VCF Operations** (9.1 or later) as a third source (`--source vcfops`, or
*Source* on the web page). With one VCF Operations account the collector reads the fleet
(deployed components and their versions, fleet-level and instance-level management
services), the VCF instances with their management and workload domains, every
fleet-managed **certificate** and **password account** with its expiry state (Expired,
Expiring within `--cert-warn-days` / `--password-warn-days`, or OK), password policies and
their compliance, and the VCF integration's inventory, into
`VEAT-Collector_vcfops_export_<VCF Operations>_<date>.xlsx` (19 sheets). Passwords are never
read. Since 1.10.1 the instances, domains, components (with versions, ESX hosts included) and
management services come from VCF Operations' own inventory, so they are filled even when Fleet
Lifecycle does not answer; since 1.10.2 the component nodes too. See *VCF Operations* below.

Since 1.9.0 (web page): a **Logs** page holds the collector summaries (one CSV per
collection run), each deletable, or all at once; they no longer appear among the exports.
Each list under **Data Sources** records whether it holds vCenter Servers or Cloud Director
sites (chosen when uploading, changeable later), and *New collection* and *Schedules* offer
only the lists of the source picked. The Exports page no longer offers the latest export of
every vCenter in a folder as one ZIP, or uploading them all at once (each vCenter folder
still has its own *Download latest* and *Upload*).

Since 1.8.1: export names carry the vCenter or Cloud Director they come from
(`VEAT-Collector_export_all_vc01.example.local_2026-12-10_09.14.03.xlsx`), so a file can be
told apart outside its folder; exports with the older names are still listed, kept,
uploaded and pruned. On the web page the lists are now under **Data Sources**.

Since 1.8.0: **VMware Cloud Director** as a second source. A list (same CSV format) is
collected either as vCenter Servers or as Cloud Director sites (`--source vcd`, or
*Source* on the web page). With one provider account (`user@System`) the collector reads
the provider configuration (cells, vCenters, NSX Managers, provider VDCs, hosts,
datastores, network pools, external networks, IP Spaces, edge clusters, VM policies,
global roles, rights bundles, certificates, plug-ins, settings) and every tenant
(organizations and their settings, org VDCs, VDC groups, edge gateways with NAT,
firewall, IPsec, routes and load balancing, distributed firewall, org VDC networks,
vApps, VMs with NICs and disks, catalogs, templates, media, named disks, users, groups,
roles) into `VEAT-Collector_vcd_export_<Cloud Director>_<date>.xlsx` (48 sheets). See *VMware Cloud
Director* below.

Since 1.7.0: **host storage devices** — a new sheet, `vHostDisk` (every local disk and
every NVMe device of every host: size, transport, adapter, model, partitions and what
already uses it: vSAN, VMFS, an NVMe memory tier or ESX itself), and the host's **memory
tiering** settings on vHost (NVMe tier size, `Mem.TierNvmePct`, persistent memory). VEAT
uses them to tell whether a cluster can turn on NVMe memory tiering. See *Host storage
devices* below.

Since 1.6.0: **GPUs** — two new sheets, `vHostGPU` (every physical GPU of every host:
model, vendor, PCI IDs, memory, graphics mode, passthrough, SR-IOV, vGPU profiles and the
VMs using it) and `vVMGPU` (every GPU of every VM: vGPU profile, DirectPath I/O, Dynamic
DirectPath I/O, 3D graphics on the host GPU) — and the **physical NIC model** on vNIC
(model, vendor and the VID/DID/SVID/SSID PCI IDs used for compatibility checks). See
*GPUs and adapter models* below.

Since 1.5.0: **retention** on schedules and collections (keep the newest N collections of
each vCenter; older ones are deleted here and their uploaded ZIPs moved to the Box or
Google Drive trash), **deleting exports** from the Exports page (one collection, every
collection but the newest, or a whole vCenter folder), and accounts with more than the
Read-only role are collected without complaint. See *Retention* and *Deleting exports*
below.

Since 1.4.0: **uploads to Box or Google Drive** (one ZIP per vCenter collection, in a
folder per collection date) after a collection or on demand, and **scheduled
collections** (daily, weekly or monthly, uploads included). See *Uploads to Box or
Google Drive* and *Schedules* below.

Since 1.3.0 the workbook also holds what vCenter knows about **vSphere Supervisors and
VPCs**: Supervisors, their workload networks, vSphere Namespaces, Supervisor Services, VM
classes, zones, and the NSX projects, VPCs, subnets, VPC connectivity profiles and IP
blocks vCenter shows. See *Supervisors and VPCs* below.

Since 1.1.0: a **web service** (HTTPS, administrator login, VCF Operations look) to
browse and download the collected files, one by one or the latest export of every
vCenter in one ZIP, and to run collections with every command-line option from the
browser. See *Web service* below.

```
veat-collector collect -i vcenters.csv -o /var/lib/veat-collector/exports
```

```
exports/
├── vcenter01.example.local/
│   ├── VEAT-Collector_export_all_vcenter01.example.local_2026-12-05_09.14.03.xlsx  ← import this into VEAT
│   ├── VEAT-Collector_export_all_vcenter01.example.local_2026-12-05_09.14.03_csv/  ← only with --csv (same run)
│   ├── veat-collector-debug.log                                                    ← per-vCenter debug log
│   └── collection-summary.json                                                     ← counts, timings, warnings
├── vcenter02.example.local/ …
└── veat-collector-summary_2026-12-05_09.15.40.csv                                  ← one line per vCenter
```

## Contents of this release

| Path | What it is |
| --- | --- |
| `bin/veat-collector` | Prebuilt x86_64 binary. Needs only glibc ≥ 2.17 (Photon OS 3, 4 and 5 all qualify); TLS is built in (rustls), so no OpenSSL. |
| `install.sh`, `uninstall.sh` | Installer for Photon OS (works offline; nothing is downloaded). Sets up the web service. |
| `packaging/` | systemd unit and configuration template of the web service. |
| `examples/*.csv` | CSV templates: `vcenters.csv`, `vcd.csv`, `vcfops.csv`, `nsx.csv`, `sddcm.csv`, `vcfa.csv`, `avi.csv`, `recovery.csv`, `logs.csv` (each says which account its source needs). |
| `docs/WORKBOOK-LAYOUT.md` | Every sheet and column written, and how faithful each area is. |
| `source/` | Full source with **every Rust dependency vendored** (`source/vendor`, Linux x86_64 only, without the crates' own test suites), so the binary can be rebuilt with no internet access. |
| `scripts/build-from-source.sh` | Rebuilds `bin/veat-collector` from `source/` (offline). |
| `SHA256SUMS` | Checksums of the files above. |

## Install on Photon OS

```bash
tar xzf veat-collector-1.4.0.tar.gz
cd veat-collector-1.4.0
sudo ./install.sh            # verifies checksums and glibc, installs, starts the web service
```

The installer:

* puts the binary in `/opt/veat-collector/releases/1.4.0` (with a `current` link and
  `/usr/local/bin/veat-collector`);
* creates the service account `veat-collector` (group first, as Photon OS needs),
  `/etc/veat-collector/web.toml` (port 8443) and `/var/lib/veat-collector/` (exports and
  everything the web service keeps);
* creates a self-signed certificate for the web page (no openssl needed) and the
  administrator password: it asks for one, or generates one (printed at the end; you must
  change it at the first sign-in);
* installs and starts `veat-collector-web.service` and opens the port in iptables
  (`/etc/systemd/scripts/ip4save` on Photon OS);
* keeps `/etc/veat-collector/vcenters.csv` (mode 0600, root only) for command-line runs.

Options: `--port N`, `--cert-name NAME` (extra name for the certificate), `--no-web`
(command line only), `--no-firewall`, `-y` (no questions). Upgrading from 1.0.0 or 1.1.0: run
the new `install.sh`; existing exports are kept, made readable by the web service and still
recognised (their workbooks keep the old file names).
`sudo ./uninstall.sh` removes the program and the web service; add `--purge` to also
remove `/etc/veat-collector`, `/var/lib/veat-collector` and the service account. Nothing
is downloaded, so the same bundle works online and offline.

Without root you can run `bin/veat-collector` straight from the extracted folder.

## Web service

Open `https://<server>:8443` and sign in as `admin`.

| Page | What it does |
| --- | --- |
| **Exports** | Every vCenter, Cloud Director or VCF Operations folder with its last status, VM and host counts (Cloud Director folders are labelled and show organizations and org VDCs; VCF Operations folders show instances and domains, and their folder page the certificates and password accounts with how many are expired or expiring). Download any file or a folder as ZIP; in a vCenter or Cloud Director folder, **Download latest** (newest workbook and its CSV folder, the debug log and the collection summary) and **Upload** (its newest collection, to Box or Google Drive). Logs and JSON can be viewed in the page. **Delete** removes one collection, every collection but the newest, or a whole vCenter folder (see *Deleting exports*). |
| **New collection** | Every `collect` option: source (vCenter Server, VMware Cloud Director or VCF Operations; options that only apply to vCenter are hidden for the others, and the certificate and password expiry windows are shown for VCF Operations), list (only the lists of that source), vCenters at a time, certificate checks and CA bundles, timeout, proxy, output folder, workbook / CSV, time zone, tags, custom attributes, vFileInfo, write-privilege override, anonymization (stable key, private map), performance and vHealth thresholds. Shows the equivalent command line. *Test connections* runs `check`. |
| **Logs** | The collector summaries (`veat-collector-summary_<date>.csv`, one per collection run, in its output folder): date, output folder, the servers of the run and how many were collected. View, download, delete one, or **Delete all summaries**. Exports and debug logs are not touched. |
| **Runs** | Live progress per vCenter (phase, VMs read, upload), the log, stop button, result, links to the files and to the uploaded ZIPs. One collection runs at a time; a stop logs every vCenter session out and keeps no partial files. |
| **Schedules** | Collections that run by themselves: daily, weekly or monthly at a time in a chosen time zone, with every collection option, the upload destinations and retention (keep the newest N collections). Next run times, last result, run now, enable or disable. |
| **Data Sources** | Upload the CSV lists of vCenter Servers, Cloud Director sites or VCF Operations (the same format), choosing what the list holds; it is checked with the command-line rules (errors name the line). View it with passwords masked, test (by the list's source), change its source, delete. *New collection* and *Schedules* offer only the lists of the source picked, and refuse a list of another kind. A template for each. Lists are stored readable by the service only and can never be downloaded. |
| **Certificates** | VMCA root certificates the collector trusts; the web certificate (upload your own or create a new self-signed one, used at once). |
| **Anonymization** | The key that keeps pseudonyms stable across runs (created here, or uploaded from your command-line `--anon-key-file`), and the private maps of anonymized runs (kept outside Exports, never in a ZIP). |
| **Uploads** | Box and Google Drive destinations: add, test, edit, delete, with the one-time setup steps for each service. |
| **Compare & layout** | Upload a reference export of the same vCenter and compare it with a collector export (`compare --values`); every sheet and column of the vCenter, Cloud Director and VCF Operations workbooks. |
| **Settings** | Change the password; addresses, data folder, free space, sessions. |
| **About** | Version, credits and the third-party licenses of the web page. |

Security: HTTPS only (TLS 1.2/1.3, rustls); one administrator account (scrypt hash);
server-side sessions in an HttpOnly, Secure, SameSite=Strict cookie that end after 30
minutes idle or 12 hours; a CSRF token on every change; five wrong passwords from one
address lock it for 10 minutes; a strict Content-Security-Policy; every path checked
against the exports folder. Collections run as the unprivileged `veat-collector` account
in a hardened systemd unit, by the same binary as on the command line.

Forgot the password: `sudo veat-collector web-password` on the server. New self-signed
certificate: `sudo veat-collector web-cert --force [--name extra.example.local]`.
`/etc/veat-collector/web.toml` sets the port (`listen`), the data folder, an alternative
certificate path and the session times; restart with `systemctl restart veat-collector-web`.

| Folder under `/var/lib/veat-collector` | Content |
| --- | --- |
| `exports/` | Collected files (shared with command-line runs: write there with `-o /var/lib/veat-collector/exports` to see them in the browser). |
| `inputs/` | Uploaded lists, shown under *Data Sources* (mode 0600). |
| `ca/` | Uploaded CA certificates. |
| `keys/anon.key`, `maps/` | Anonymization key and maps (mode 0600). |
| `destinations.json` | Upload destinations with their secrets (mode 0600). |
| `runs/` | Run history and logs. |
| `web/` | Password hash, web certificate, schedules. |

## Uploads to Box or Google Drive

Each collected vCenter goes up as **one ZIP**, named `<vCenter folder>_<collection
stamp>.zip`, holding that collection's workbook, CSV folder, collection summary and debug
log. It lands in a folder named after the collection date (`YYYY-MM-DD`, created when
missing) under the destination folder. Uploading the same collection again replaces the
file (a new version in Box, new content in Google Drive). The anonymization map never
leaves the server.

| | Box | Google Drive |
| --- | --- | --- |
| Sign-in | A Custom App with **Server Authentication (Client Credentials Grant)**, authorized once by a Box admin (Admin Console › Integrations › Platform Apps Manager). Uploads as the app's service account (enterprise ID), or as a managed user (user ID; the app needs *App + Enterprise Access* and *Generate user access tokens*). | A **service account** key (JSON) from a Google Cloud project with the Google Drive API enabled. |
| Destination folder | Shared with the app's service account (AutomationUser_…@boxdevedition.com, shown by *Test*) as Editor or Uploader; **Editor** when retention should also remove older ZIPs. | In a **Shared Drive** where the service account is Content manager or Contributor; **Content manager** when retention should also move older ZIPs to the trash. Service accounts have no storage of their own: a folder in a personal My Drive is refused. |
| Large files | Up to 50 MB in one request, larger ZIPs in a chunked upload session (SHA-1 checked per part and for the whole file). | Resumable upload in 8 MiB chunks; an interrupted chunk resumes where the server stopped. |
| Network | HTTPS to `api.box.com` and `upload.box.com`. | HTTPS to `oauth2.googleapis.com` and `www.googleapis.com`. |

Destinations are set up on the **Uploads** page: a name, the folder (paste its link or
ID), the credentials, and optionally an HTTPS proxy and an extra CA bundle (for a
TLS-inspecting proxy, from *Certificates*). *Test* signs in and checks that the folder
exists and accepts files, and says why not. Client secrets and keys are kept in
`/var/lib/veat-collector/destinations.json` (0600, service account only) and are never
shown again; editing a destination keeps them unless new ones are given.

Then choose destinations under *Upload* on a collection or a schedule (each vCenter is
uploaded as soon as it is collected), or use **Upload** on the Exports page for
collections already there. A failed upload does not fail the collection: the run ends
*Completed with errors*, names the destination and the reason, and the files stay in
Exports.

From the command line (root, using the destinations set up on the web page):

```
veat-collector destinations                          # list them
veat-collector destinations --test "Box archive"     # sign in and check the folder
veat-collector collect -i list.csv -o /var/lib/veat-collector/exports --upload "Box archive"
veat-collector upload --to "Box archive" /var/lib/veat-collector/exports              # newest of every vCenter
veat-collector upload --to "Drive" .../vc01/VEAT-Collector_export_all_vc01_2026-12-06_02.00.05.xlsx  # that collection
```

`--upload` and `--to` can be repeated; `--destinations FILE` points to another
destinations file. The exit code is 2 when an upload failed.

## Schedules

The **Schedules** page runs collections by themselves: **daily**, **weekly** on chosen
days (e.g. Sunday to Thursday) or **monthly** on a day of the month (29-31 run on the
last day of shorter months, or choose *Last day*), at a time in a chosen time zone (the
browser's zone is suggested; daylight-saving changes are handled). Each schedule has the
full collection form, upload destinations included, and the page shows the next three
run times as you edit.

* The web service starts scheduled collections exactly like one started from the page;
  they appear under Runs with the schedule's name.
* One collection runs at a time: a schedule that comes due while another collection runs
  waits for it, up to an hour, then is recorded as skipped.
* Runs missed while the web service is stopped are not made up later.
* *Run now* starts a schedule at once; a disabled schedule is kept but never runs.
* A list, CA bundle or destination that a schedule uses cannot be deleted until
  the schedule is changed.
* *Retention* (below) keeps the exports of a recurring schedule from growing without end.

## Retention

Under *Retention* on a schedule (or a single collection), **Keep only the newest
collections** with a number N (1-1000). After each vCenter has been collected and
uploaded, its collections beyond the newest N are removed, oldest first:

1. the collection's ZIP is moved to the **trash** in every destination chosen under
   *Upload* of that schedule (Box trash, or the Shared Drive's trash in Google Drive),
   together with its date folder when that is left empty;
2. then its workbook and CSV folder are deleted here.

The newest N collections, `collection-summary.json` and the debug log always stay.
Nothing is deleted for a vCenter whose collection or upload failed, and when a
destination refuses (for example a Google service account that is only Contributor),
that collection and the newer ones stay here so the next run tries again; the run ends
*Completed with errors* and says why. Only the destinations of the schedule are touched:
copies uploaded elsewhere stay. Each run shows, per vCenter, what was deleted and
trashed; the debug log has the same line.

From the command line: `--keep N` (0, the default, keeps everything), for example
`veat-collector collect -i list.csv -o /var/lib/veat-collector/exports --upload "Box archive" --keep 8`.

## Deleting exports

On the **Exports** page, inside a vCenter folder:

* **Delete** on a workbook or CSV folder row deletes that collection (its workbook and
  CSV folder together);
* **Delete older** deletes every collection but the newest;
* **Delete vCenter** deletes the whole folder (all collections, the summary and the debug
  log). The same **Delete** is on each vCenter row of a folder listing.

Each asks for confirmation first. Only the files on the server are deleted: copies
uploaded to Box or Google Drive stay. Deleting waits while a collection or an upload is
running. Folders written by an older command-line run as root may refuse: delete those as
root.

## The vCenter list (CSV)

```csv
fqdn,ip,username,password
vcenter01.example.local,10.0.0.10,svc-veat@vsphere.local,ChangeMe!
vcenter02.example.local,,EXAMPLE\svc-veat,"pass,with,commas"
```

* `fqdn` – the vCenter name. It is used for TLS (certificate name), for the per-vCenter
  directory and for the *VI SDK Server* column, exactly as you type it.
* `ip` – optional. When set, the collector connects to this address while still
  presenting the FQDN, so DNS is not needed. When `fqdn` is empty, the IP is used for
  everything.
* `username`, `password` – the collection account (see below). Quote a password that
  contains commas or quotes (`"a,b"`, `"say ""hi"""`). Spaces are kept.
* `port` – optional extra column (default 443).
* Lines starting with `#` are ignored; `;` is accepted as separator.

The file holds passwords: keep it `chmod 600` (the collector warns otherwise). Passwords
never appear in logs, summaries or exports.

A list of VMware Cloud Director sites or of VCF Operations has the same format (see
*VMware Cloud Director* and *VCF Operations*).

## The account: administrator-level visibility

The collector only reads, so any account that can see the whole inventory works. A
dedicated service account with the built-in **Read-only** role on the whole inventory is
the cleanest choice:

1. vSphere Client → *Administration → Access Control → Global Permissions → Add*.
2. User: the service account (SSO or AD). Role: **Read-only**. Tick **Propagate to children**.

A global permission covers every vCenter in the SSO domain and also the tag service
(needed for the tag columns). A permission on each vCenter's root object with *Propagate
to children* works too.

Before collecting, the collector reads the account's effective privileges on the root
folder (`AuthorizationManager.FetchUserPrivilegeOnEntities`) and logs them:

* privileges beyond the Read-only role (an administrator account, for example) are
  listed in the debug log for the record; the collection goes ahead as usual (since
  1.5.0 there is no warning and nothing to override; `--allow-write-privileges` is still
  accepted and does nothing).
* `Global.Licenses` and `Datastore.Browse` fill vLicense and vFileInfo.
* no `System.Read` on the root → warning: the export would be incomplete.

The Supervisor and VPC sheets need nothing more: the vCenter APIs behind them ask for
`System.Read`, which the Read-only role includes.

With the Read-only role, **vLicense** and *Assigned License(s)* stay empty
(they need `Global.Licenses`) and **vFileInfo** stays empty (it needs `Datastore.Browse`
and `--get-file-info`).

Run `veat-collector check -i vcenters.csv` to test reachability, login and visibility of
every vCenter without collecting anything.

## Collecting

```bash
veat-collector collect -i /etc/veat-collector/vcenters.csv -o /var/lib/veat-collector/exports
```

| Option | Default | Purpose |
| --- | --- | --- |
| `-p, --parallel N` | 50 | vCenters collected at the same time (1–50). More rows than that are queued. |
| `--ca-bundle FILE` | – | Trust the vCenter VMCA root (download `https://<vcenter>/certs/download.zip`, use the `.0` / PEM file). Repeatable. |
| `--bypass-ssl-check` | off | Skip certificate checks. Certificates are verified by default. |
| `--csv` | off | Also write one CSV file per sheet (`VEAT-Collector_tab<sheet>.csv`) in `VEAT-Collector_export_all_<vCenter>_<date>_csv/`, named after the workbook of the same run. |
| `--no-xlsx` | off | Only the CSV files (with `--csv`). |
| `--anonymize` | off | See *Anonymization*. |
| `--exclude-tags`, `--exclude-custom-annotations` | off | Leave out vSphere tags or custom attributes. |
| `--get-file-info` | off | Fill vFileInfo by browsing every datastore (needs `Datastore.Browse`; slow). |
| `--timezone ZONE` | local | Time zone of the timestamps and file names: `local`, `UTC` or an IANA name such as `Asia/Riyadh`. Photon OS usually runs in UTC, so set the zone the exports should show. Zone data is built in. |
| `--utc` | off | Same as `--timezone UTC`. |
| `--timeout S` | 600 | Per-request timeout. |
| `--use-env-proxy` | off | Honour `HTTPS_PROXY`/`NO_PROXY` (by default vCenters are reached directly). |
| `--vm-batch`, `--vm-parallel` | 100, 4 | VMs per request and requests in flight per vCenter. |
| `--upload NAME` | – | Upload each vCenter's collection (one ZIP) to this destination as soon as it is collected; repeatable. See *Uploads to Box or Google Drive*. |
| `--destinations FILE` | `/var/lib/veat-collector/destinations.json` | Where the destinations set up on the web page are kept. |
| `--keep N` | 0 (all) | Retention: after each vCenter, keep its newest N collections; older ones are deleted, and their ZIPs in the `--upload` destinations moved to the trash. See *Retention*. |
| `--source S` | `vcenter` | What the list holds: `vcenter` (vCenter Servers), `vcd` (VMware Cloud Director sites, see *VMware Cloud Director*) or `vcfops` (VCF Operations 9.1 or later, see *VCF Operations*). Also on `check`. |
| `--cert-warn-days N`, `--password-warn-days N` | 30, 14 | VCF Operations: a certificate or password expiring within N days is marked Expiring and listed on `vcfopsHealth` (1–3650). |
| `-q, --quiet` | off | Only warnings, errors and the summary on screen (the debug logs are always complete). |

Exit code: `0` all vCenters collected (and uploaded), `2` at least one failed (or an
upload or retention failed), `1` invalid input, `130` stopped. Ctrl+C (or SIGTERM) stops cleanly: requests in flight finish, every vCenter
session is logged out, and unfinished vCenters keep no partial files; a second Ctrl+C
exits at once.

### Speed

Everything is read with the vSphere PropertyCollector in bulk (container views, paged
`RetrievePropertiesEx`), not object by object: a 1,250-VM simulated vCenter took 36 SOAP calls in total.
VMs are fetched in batches with several requests in flight and streamed straight into
the workbook in name order, so memory stays flat however large the vCenter is. Each vCenter
being collected needs about 50 open files (90 with `--csv`): the collector raises its
open-file limit to the system maximum and, if that is still too low for `--parallel`,
collects fewer vCenters at a time and says so.
Measured against the vSphere API simulator (vcsim): 1,250 VMs collected and written in
1.4 s using 100 MB of memory; 50 vCenters (2,400 VMs, 1,000 hosts in total) collected at
the same time in 8.3 s with a 455 MB peak, simulators running on the same machine. Real
vCenters answer more slowly than the simulator, so expect minutes, not hours, for very
large ones.

### Debug log and error messages

Each vCenter directory has `veat-collector-debug.log`: every phase, every SOAP call with
size and duration, object counts, warnings and the final result. Failures are explained
in plain words, for example:

* `TLS certificate of vc01 is not trusted. Download the vCenter root CA (https://vc01/certs/download.zip), pass it with --ca-bundle <file.pem>, or use --bypass-ssl-check`
* `TLS certificate of vc01 does not match the name used to connect; put the name the certificate was issued to in the CSV 'fqdn' column …`
* `cannot resolve vc01: add the vCenter IP address to the CSV 'ip' column or fix DNS on this machine`
* `connection refused by vc01:443: check the address and that port 443 is open`
* `Login failed: … (InvalidLogin) — incorrect user name or password (or the account is locked/expired)`
* `retention: keeps the newest 4: Google Drive 'Archive': … (moving files to the trash in a Shared Drive needs the Content manager role for the service account)`
* `VM web01 (vm-123) could not be read and is missing from the export: …` (one bad VM never
  loses the rest: a failing batch is retried VM by VM)

For support, `VEAT_COLLECTOR_TRACE=1 veat-collector collect …` also writes the raw SOAP
responses (never the requests, which carry the password) into the debug log.

## Host storage devices

Collected on every run; nothing extra to grant (the Read-only role is enough). One row
per local disk and per NVMe device (local or over a fabric) of each host; SAN LUNs are left
out (vMultiPath lists the ones that back datastores).

| Sheet | One row per | Columns |
| --- | --- | --- |
| `vHostDisk` | local disk or NVMe device of a host | Host, datacenter, cluster, device (canonical name), display name, NVMe, local, SSD, transport (`PCIe`, `Block`, `SAS`, `TCP`, `RDMA`, `Fibre Channel` …), adapter (vmhba), adapter model, driver, vendor, model, revision, serial number, capacity, block size, operational state, number of partitions, used by (`Free`, `vSAN`, `VMFS`, `Memory tier`, `ESX system`, `VFFS`, `Other partitions`), VMFS datastores on it, vSAN role (`OSA cache`, `OSA capacity`, `ESA`) and whether it holds an NVMe memory tier partition |

* Partitions come from `RetrieveDiskPartitionInfo`, one call per host for its listed
  devices. When a host's partitions cannot be read, `Used by` stays empty for it (unknown,
  not free) and the run logs one warning.
* vHost has three columns more after `Memory Tiering Type`: `Memory Tier NVMe MiB` (the
  NVMe tier ESX reports), `Memory Tier NVMe %` (the `Mem.TierNvmePct` setting, ESX 8.0
  Update 3 and later) and `Persistent Memory MiB`.

## GPUs and adapter models

Collected on every run from what vCenter already knows about the hosts' PCI devices; no
option, nothing extra to grant (the Read-only role is enough). The sheets are empty when
there are no GPUs.

| Sheet | One row per | Columns |
| --- | --- | --- |
| `vHostGPU` | physical GPU of a host | Host, datacenter, cluster, PCI address, model, vendor, VID/DID/SVID/SSID, graphics type (Basic, Shared, Shared Direct, Direct) and the configured type, memory, passthrough capable/enabled/active, SR-IOV virtual functions, number and names of the VMs using it, assignment policy (Performance or Consolidation) and the host's vGPU profiles |
| `vVMGPU` | GPU device of a VM | VM columns, device, type (`vGPU`, `DirectPath I/O`, `Dynamic DirectPath I/O`, `Shared graphics (vSGA)`), vGPU profile, model, vendor, VID/DID, PCI address, Dynamic DirectPath custom label, vGPU vMotion support, 3D renderer, graphics memory, then the usual VM tail (annotation, datacenter, cluster, host, folder, OS, ids) |

* A host GPU is a display controller from NVIDIA, AMD or Intel, or any device the host
  lists as a graphics device. The management controller's VGA (Matrox, ASPEED …) and a
  nested host's virtual SVGA are left out.
* The SR-IOV virtual functions of a GPU (vGPU on Ampere and later) are counted in
  `SR-IOV VFs`, not listed as GPUs of their own.
* `VMs` joins the VMs using shared graphics or vGPU on the GPU (as the host reports them,
  so running VMs) and the VMs holding it through DirectPath I/O (configured VMs on that
  host; for Dynamic DirectPath I/O, running VMs it is assigned to).
* A vGPU is placed on the GPU the host lists the VM under; a powered-off vGPU VM shows its
  profile but no GPU. DirectPath I/O devices that are not GPUs (a NIC, an NVMe) are not
  listed in vVMGPU. 3D graphics count as `Shared graphics (vSGA)` when the renderer is
  *Hardware*, or *Automatic* on a VM the host lists on a GPU.
* vNIC gains `Model`, `Vendor`, `VID`, `DID`, `SVID` and `SSID` before the VI SDK columns:
  the physical adapter behind each vmnic (for example `Ethernet Controller X710 for
  10GbE SFP+`, `Intel(R)`, `8086`, `1572`), matched by PCI address. PCI IDs are four
  lower-case hex digits, as in the Broadcom Compatibility Guide.
* With `--anonymize`, host and VM names on these sheets are pseudonymized like
  everywhere else (the `VMs` column too); models and PCI IDs are not.

## Supervisors and VPCs

The collector reads these from **vCenter's own vSphere Automation REST API**, in the same
REST session as the tags and alongside the inventory. It never signs in to a Supervisor
or to NSX, and nothing is changed.

| Sheet | One row per | From |
| --- | --- | --- |
| `vSupervisor` | Supervisor | Status, Kubernetes version and available upgrades, clusters, datacenter, zones, size, network provider, API endpoints and API servers, control plane network (mode, starting IP, count, mask, gateway, floating IP), DNS/NTP, workload networks, service/pod/ingress/egress CIDRs, NSX edge cluster and tier-0, NSX project, VPC connectivity profile and default private CIDRs, load balancers, storage policies, image registry, content libraries, vSphere Pods, CPU/memory/storage used and capacity, namespace count, installed Supervisor Services, messages and unmet conditions |
| `vSupervisorNet` | workload network of a Supervisor | Primary or not, provider, port group, IP mode, address ranges, mask, gateway, NSX namespace/ingress/egress CIDRs, namespaces using it |
| `vSupervisorService` | Supervisor Service and Supervisor it is installed on | State, description, registered versions, installed and desired version, configuration status (services installed nowhere get one row with no Supervisor) |
| `vNamespace` | vSphere Namespace | Supervisor, clusters, status, description, self-service and creator, CPU/memory/storage used and limits, storage policies with limits, VM classes, content libraries, zones, networks or VPC with private CIDRs, permissions, messages |
| `vVMClass` | VM class | vCPUs, memory, CPU/memory reservation, vGPU profiles, DirectPath I/O devices, namespaces, VM count |
| `vZone` | vSphere Zone | Description, clusters, Supervisors, namespaces |
| `vNSXProject` | NSX project | Default or not, NSX path, tier-0/gateways, edge clusters, external IP blocks, VPC connectivity profiles, VPC count |
| `vVPC` | VPC | Project, NSX path, VPC connectivity profile, private CIDRs, subnet count, namespaces using it |
| `vVPCSubnet` | VPC subnet | Subnet, VPC and project with their ids and NSX paths |
| `vVPCProfile` | VPC connectivity profile | Project, default or not, transit gateway and its network stack (centralized or distributed), external and private transit gateway IP blocks |
| `vIPBlock` | IP block of a project or profile | Kind (external or private TGW), CIDRs, ranges, used and available IPs, available ranges, profiles using it |

* Which APIs exist depends on the vCenter release: Supervisor clusters, namespaces, VM
  classes and Supervisor Services from vSphere 7.0 (Services 7.0 U3), Supervisor
  summaries, topology and zones from 8.0 U1, NSX projects, VPCs and connectivity profiles
  from 9.0. Older releases simply leave those sheets empty, and so does a vCenter without
  Supervisors or NSX VPCs.
* An API the account may not read gives one warning (`ok-with-warnings`) naming what is
  missing; the rest of the export is unaffected.
* Storage policies, content libraries, port groups, distributed switches and clusters
  are shown by name, not by id.
* vHealth gains three checks: a Supervisor whose configuration status is not *RUNNING*,
  a Supervisor whose Kubernetes status is not *READY*, and a vSphere Namespace in *ERROR*.

## VMware Cloud Director

Since 1.8.0 a list can hold **VMware Cloud Director** sites instead of vCenter Servers.
The CSV format is the same; the source is chosen when collecting:

```bash
veat-collector check   --source vcd -i /etc/veat-collector/vcd.csv
veat-collector collect --source vcd -i /etc/veat-collector/vcd.csv -o /var/lib/veat-collector/exports
```

On the web page, a list is uploaded under *Data Sources* as a list of vCenter Servers or of
Cloud Director sites (since 1.9.0; lists from earlier versions are recorded from the
schedules and runs that used them, otherwise `…@System` user names mean Cloud Director, and
the source can be changed). *New collection* and *Schedules* have a **Source** field and
offer only the lists of that source; *Test connections* tests a list as what it holds. On
the command line, checking a vCenter as Cloud Director, or the other way round, fails with a
message that says so.

```csv
fqdn,ip,username,password
vcd.example.local,10.0.0.20,svc-veat,ChangeMe!
```

* `fqdn` – the Cloud Director public address (the name of the cells or their load
  balancer); `ip` and `port` as for vCenter.
* `username` – a **provider** account of the `System` organization, `svc-veat` or
  `svc-veat@System` (a bare name gets `@System`). A tenant account (`user@org`) is
  refused: one provider account reads the provider configuration and every tenant, so no
  tenant credentials are needed.
* Certificates: as for vCenter, verified by default; `--ca-bundle` the CA that signed the
  Cloud Director public certificate, or `--bypass-ssl-check`.

**The account.** *System Administrator* works. For a reading-only account, create a
provider role (*Administration → Provider Access Control → Roles*) with the **View**
rights of every area (organizations, provider VDCs, vCenters, NSX, networks, edge
gateways, vApps, catalogs, users and roles, extensions and settings) and assign it to a
provider user. Anything the account may not read is reported in one warning
(`ok-with-warnings`) naming the APIs; the rest of the workbook is unaffected. The
collector only sends `GET` requests, apart from opening and closing its session.

**API version.** The collector asks the site which API versions it offers
(`/api/versions`) and uses the newest it knows, up to API 40.0. Cloud Director 10.0 (API
33.0) and later work; before 10.4 (API 37.0) IP Spaces and some network services do not
exist and a warning says so. The check line, `vcdSite` and `vcdMetaData` show the Cloud
Director version and the API version used.

**What is collected** — `VEAT-Collector_vcd_export_<Cloud Director>_<date>.xlsx`, 48 sheets, each with a
`VCD Server` column at the end:

| Level | Sheets |
| --- | --- |
| Site | `vcdSite` (version, API version, counts of everything below), `vcdCell` (cells: primary IP, active, version) |
| Provider: infrastructure | `vcdVCenter` (attached vCenters: URL, version, listener state, cluster health, capacity), `vcdNsxManager`, `vcdProviderVdc` (CPU, memory and storage allocation, limit and use, datastores, resource pools, GPU and Kubernetes enabled), `vcdPvdcStoragePolicy`, `vcdHost`, `vcdDatastore` |
| Provider: networking | `vcdNetworkPool`, `vcdExternalNetwork` (backing, gateway, IP ranges, dedicated organization or edge gateway, IP Spaces), `vcdIpSpace` (public, shared and private IP Spaces: scopes, ranges, prefixes, floating IP use), `vcdEdgeCluster` |
| Provider: policies and access | `vcdComputePolicy` (VM sizing, placement and vGPU policies with their org VDCs), `vcdGlobalRole` and `vcdRightsBundle` (with the tenants they are published to), `vcdCertificate` (certificate library: subject, issuer, validity, days left), `vcdPlugin` (UI plug-ins), `vcdSettings` (general, LDAP and e-mail settings, one row per setting) |
| Tenant: organizations | `vcdOrg` (quotas, catalog publishing, leases, LDAP mode, lockout policy), `vcdOrgSettings` (the settings Cloud Director returns with each organization, such as general, lease, LDAP, e-mail and password policy settings, one row per setting) |
| Tenant: resources | `vcdOrgVdc` (allocation model, CPU and memory allocation, reservation, limit, use and guarantees, storage, quotas, counts, default VM policy), `vcdVdcStoragePolicy`, `vcdVdcComputePolicy` (VM policies assigned to each org VDC), `vcdVdcGroup` |
| Tenant: networking | `vcdEdgeGateway` (uplinks, IPs, edge cluster, BGP, DNS and DHCP forwarders, load balancer, rule counts), `vcdNatRule`, `vcdFirewallRule` (gateway firewall, in order), `vcdDfwRule` (distributed firewall of each VDC group, in order), `vcdFirewallGroup` (IP sets, static and dynamic groups), `vcdAppPortProfile`, `vcdIpsecVpn`, `vcdStaticRoute`, `vcdLbVirtualService`, `vcdLbPool`, `vcdOrgNetwork` (routed, isolated, imported and direct networks with their gateways, ranges and DNS) |
| Tenant: workloads | `vcdVApp`, `vcdVM` (guest OS, CPU, memory, disks, NICs, primary IP, storage and VM policies, compliance, hardware version, VMware Tools, firmware, TPM, encryption, host, datastore, vCenter and the VM's name in vCenter), `vcdVMNic` (network, adapter, IP mode, IP and external IP, MAC), `vcdVMDisk` (size, controller, bus and unit, storage policy, IOPS, named disk) |
| Tenant: content | `vcdCatalog`, `vcdVAppTemplate`, `vcdMedia`, `vcdNamedDisk` |
| Tenant: access | `vcdUser` (roles, provider type, locked, quotas), `vcdGroup`, `vcdRole` (each organization's roles) |
| Collector | `vcdHealth`, `vcdMetaData` |

`veat-collector layout --source vcd` (and *Compare & layout* on the web page) lists every
column; `docs/WORKBOOK-LAYOUT.md` describes them.

* Objects are shown by name (organization, org VDC, provider VDC, vCenter), not by URN.
* Never written: passwords, IPsec pre-shared keys, LDAP and SMTP passwords, keys, tokens
  and certificate private keys, and user e-mail addresses.
* `vcdHealth` checks: inactive cells; disabled vCenters, a listener that is not
  connected, a cluster health other than green; hosts in maintenance, not connected or
  hung; datastores under 10 % free; storage policies at 90 % or more of their limit;
  disabled org VDCs; edge gateways and networks that are not realized; VMs not compliant
  with their VM policy or in a failed state; expired vApp and VM leases; certificates
  expired or expiring within 30 days.
* Speed: lists are read through the query service in pages of 128 and through CloudAPI in
  pages of 64; details (each organization, org VDC, edge gateway service and VM) eight at a
  time. Busy answers (HTTP 429, 502, 503, 504) are retried.
* Large sites: CloudAPI sends a `Link` response header for every item of a page, so on a
  site with many organizations, users or edge gateways a page can carry more headers than the
  collector's HTTP client takes (100), and Cloud Director answers some lists (VDC groups, VM
  policies) with HTTP 500 once its own header limit is reached (Broadcom KB 384482). Such a
  list is read again with 32, 16 and then 8 items per page (debug log: "reading again with …
  per page"); only when 8 still fails is it a warning, naming the cause ("message head is too
  large"). The same applies to VCF Automation (`--source vcfa`).
* Options: `--parallel`, the certificate, proxy and timeout options, `--csv`/`--no-xlsx`,
  the time zone, anonymization, `--upload`, `--keep` and `-q` apply as for vCenter.
  Tags, custom attributes, vFileInfo, the VM batch options and the vHealth thresholds
  are vCenter options and have no effect (the web page hides them).
* Anonymization follows the vCenter rules (see *Anonymization*): VM names (including the
  VM's name in vCenter, whose ` (uuid)` suffix is kept), VM IP addresses (primary, NIC
  and external IPs), ESX host names and addresses. Organization, VDC, network, catalog
  and user names are kept.
* The folder, debug log, `collection-summary.json` (with `source: vcd`, organizations
  and org VDCs), uploads, retention and deleting work as for a vCenter.
* VEAT does not import the Cloud Director workbook yet. The vCenter Servers behind Cloud
  Director are still collected with `--source vcenter` for VEAT.

## VCF Operations

Since 1.10.0 a list can hold **VCF Operations** instances (VCF 9.1 or later). The CSV
format is the same; the source is chosen when collecting:

```bash
veat-collector check   --source vcfops -i /etc/veat-collector/vcfops.csv --ca-bundle ops-ca.pem
veat-collector collect --source vcfops -i /etc/veat-collector/vcfops.csv -o /var/lib/veat-collector/exports --ca-bundle ops-ca.pem
```

On the web page, upload the list under *Data Sources* as *VCF Operations instances* and pick
*VCF Operations* under *Source* on *New collection* or *Schedules*.

```csv
fqdn,ip,username,password
vcfops01.example.local,10.0.0.30,svc-veat,ChangeMe!
vcfops02.example.local,,vIDMAuthSource\svc-veat@example.local,ChangeMe!
```

* `fqdn` – the VCF Operations address (the name its certificate was issued to); `ip` and
  `port` as for vCenter (default 443).
* `username` – a **local** VCF Operations account (`svc-veat`), or `SOURCE\user` for an
  account of an authentication source configured in VCF Operations (the part before the
  backslash is the source name). No fleet, SDDC Manager or vCenter credentials are needed:
  everything is read through VCF Operations.
* Certificates: verified by default; `--ca-bundle` the CA that signed the VCF Operations
  certificate, or `--bypass-ssl-check`. Fleet Lifecycle and the other management services
  are trusted through the certificate chain VCF Operations hands over with them (plus the
  CA bundles given).

**The account.** An administrator works. For a reading-only account, give a VCF Operations
user a role with read access to **fleet management** (certificate management, password
management, password policies), the **VCF integrations** and the **inventory** (adapter
instances, resources, their properties and relationships). Anything the account may not read is reported in one warning
(`ok-with-warnings`) naming the APIs; the other sheets are written. The collector signs in
(`/suite-api/api/auth/token/acquire`), only sends `GET` requests and read-only queries, and
releases its token at the end.

**Version.** VCF Operations 9.1 or later: the fleet certificate, password and management
services APIs it reads first appeared there. An earlier release fails with a message that
says so. The check line shows the version, the account and how many certificates,
password accounts and management services it sees.

**Where the fleet comes from.** VCF Operations already monitors the fleet, and the collector
reads what it knows:

* the **VCF integrations** (adapter instances VCF Operations accepts as VCF integration
  accounts: their SDDC Manager, VCF version and domains with their type, vCenter, NSX and
  versions);
* **Infrastructure Health** (VCF deployments and domains, SDDC Manager, vCenter, NSX, vSAN
  and the VCF Operations components, with their versions and health);
* the **VCF Management Services adapter** (each VCF Services Runtime cluster and the
  management services running on it, with their parts);
* the **vCenter adapters** (ESX hosts: version, cluster, connection state);
* VCF Operations' **own nodes** and cloud proxies, the **NSX Manager nodes** and the **Avi Load
  Balancer controllers** its adapters report (address, version, size, state);
* the **management services registered** in VCF Operations (address, version, certificate);
* every **adapter instance** and whether it collects.

**Fleet Lifecycle**, registered in VCF Operations as a management service, adds its own view
(component list with sizes and nodes, release versions, SDDC lifecycle and backup settings).
The collector exchanges its VCF Operations token for a Fleet Lifecycle token (no extra
credentials) and reads each of its lists on its own: when one fails, one warning names what
failed and why (for example "Could not open JPA EntityManager"), and everything else is still
written from VCF Operations.

**What is collected** — `VEAT-Collector_vcfops_export_<VCF Operations>_<date>.xlsx`, 19
sheets, each with a `VCF Operations` column at the end:

| Area | Sheets |
| --- | --- |
| VCF Operations and the fleet | `vcfopsSite` (VCF Operations version and node status, Fleet Lifecycle version, target and available versions and the errors it answered with, counts of everything below, expired and expiring certificates and passwords, adapter instances reporting a problem, the account's roles), `vcfopsNodeService` (the VCF Operations services and their health) |
| VCF instances and domains | `vcfopsInstance` (one row per VCF instance, that is per SDDC Manager: VCF version, health, management vCenter, domains, VCF Services Runtime clusters, the VCF integration's collection and last collection; from Fleet Lifecycle when it answers: primary, SDDC group, SDDC Lifecycle, software depot, status, backup schedules and storage, SDDC group and depot certificate expiry), `vcfopsDomain` (management and workload domains: instance, type, vCenter and NSX Manager with their versions, principal storage, clusters, ESX hosts and their versions, state in VCF and in VCF Operations, health, certificates and password accounts with how many are expired or expiring) |
| Deployed components and versions | `vcfopsComponent` (every component of the fleet and of each instance, ESX hosts included: scope, instance, domain, cluster, version, type, FQDN, status, health, certificate expiry and where the row comes from; from Fleet Lifecycle also deployment, size and import status; node counts from Fleet Lifecycle, else from the nodes VCF Operations knows), `vcfopsComponentNode` (their nodes: Fleet Lifecycle's lists, then the nodes VCF Operations knows that Fleet Lifecycle did not list — its own nodes and cloud proxies, NSX Manager nodes, Avi controllers, VCF Services Runtime nodes — with instance, domain, cluster, type, address, version, size, status, health and source), `vcfopsReleaseVersion` (the VCF releases Fleet Lifecycle knows, with the component versions of each; only Fleet Lifecycle has this list, so it stays empty when Fleet Lifecycle does not answer) |
| Management services | `vcfopsMgmtService` (fleet-level services such as Fleet Lifecycle, Software Depot, Salt RaaS and Log Management, and instance-level services such as SDDC Lifecycle, Salt Master, Identity Broker, Telemetry, Real-time Metrics and the VCF Services Runtime itself: scope, instance, version, VCF Services Runtime cluster and its type, health, collection status, the parts it is made of, the endpoint registered in VCF Operations and its certificate; then registered services that run elsewhere) |
| What VCF Operations monitors | `vcfopsAdapterInstance` (every adapter instance: type, name, target, instance, collector, last collection, resources and metrics collected, the message it reports) |
| Certificates | `vcfopsCertificate` (every fleet-managed certificate: appliance, instance, domain, VCF component, endpoint, purpose, chain role, subject, issuer, SANs, CA type, status, days to expire, expiry date, **Expiry state** Expired / Expiring / OK, auto renew and its last failure; soonest expiry first), `vcfopsCertAuthority` (the configured certificate authorities, without secrets) |
| Passwords | `vcfopsPassword` (every managed account: appliance, instance, domain, user, account and credential type, alias, managed by, status, last changed, age, expiry date, days to expire, **Expiry state**; soonest expiry first — the passwords themselves are never read), `vcfopsPasswordPolicy` (length, character classes, history, expiration, warning, lockout), `vcfopsPolicyCompliance` (each component group's compliance with its policy), `vcfopsPolicyComponent` (each component's compliance and constraints) |
| VCF inventory | `vcfopsInventory` (the resources of the VCF integration, Infrastructure Health, Infrastructure Management, Management Services, Real-time Metrics and Configuration Management adapters: kind, name, health, state, collection status, adapter instance, identifiers), `vcfopsProperty` (their properties, one row each) |
| Collector | `vcfopsHealth`, `vcfopsMetaData` (versions, time zone, anonymization and the two warning windows) |

`veat-collector layout --source vcfops` (and *Compare & layout* on the web page) lists
every column; `docs/WORKBOOK-LAYOUT.md` describes them.

* **Expiry state.** A certificate expiring within `--cert-warn-days` (default 30), or a
  password within `--password-warn-days` (default 14), is *Expiring*; one already past is
  *Expired*. Days are counted from the collection time, in whole days.
* A VCF instance is one SDDC Manager: the VCF integration, the VCF deployment Infrastructure
  Health monitors and Fleet Lifecycle's SDDC lifecycle service for it are joined into one
  row. Domains are listed as the VCF integration reports them, with the state VCF
  Operations gives them (configured, not configured or removed).
* A password account with no expiry date says so (*No expiry date*).
* Never written: passwords, private keys, CA secrets and user names of CA accounts, tokens,
  and identifiers or properties that hold a password or secret.
* `vcfopsHealth` checks: VCF Operations node or services not healthy; Fleet Lifecycle down;
  an SDDC Lifecycle not healthy; an instance without a scheduled full backup; an adapter
  instance that reports a problem or has not collected for more than a day; domains not
  configured in VCF Operations; components whose health is red, orange or yellow in VCF
  Operations; ESX hosts not connected, in maintenance mode or red or orange; Fleet
  Lifecycle components or their nodes not running, or a failed import; SDDC group,
  depot, component and management service certificates expired or expiring; every
  certificate expired or expiring, and failed auto renewals; passwords expired or
  expiring; component groups and components not compliant with their password policy.
* Speed: VCF Operations lists are read in pages of 200 and properties 50 resources at a
  time (for ESX hosts only the ten properties used); Fleet Lifecycle in pages of 100. Busy answers (HTTP 429, 502, 503, 504) and
  network errors are retried.
* Options: `--parallel`, the certificate, proxy and timeout options, `--csv`/`--no-xlsx`,
  the time zone, anonymization, `--upload`, `--keep` and `-q` apply as for vCenter.
  Tags, custom attributes, vFileInfo, the VM batch options and the vHealth thresholds
  are vCenter options and have no effect (the web page hides them).
* Anonymization follows the vCenter rules (see *Anonymization*): ESX host names and
  addresses wherever they appear; appliance names are kept.
* The folder, debug log, `collection-summary.json` (with `source: vcfops`, instances,
  domains, certificates and password accounts, and how many are expired or expiring),
  uploads, retention and deleting work as for a vCenter.
* VEAT does not import the VCF Operations workbook yet.

## As-built sources (NSX, SDDC Manager, VCF Automation, Avi, Protection and Recovery, logs)

Since 1.11.0 six more products can be collected, each from its own list (same CSV format,
`fqdn, ip, username, password [, port]`) with a read-only account, each into its own workbook.
Pick the source with `--source` (or *Source* on the web page; upload the list under *Data
Sources* as the matching kind):

| `--source` | Product | Account | Workbook |
|---|---|---|---|
| `nsx` | NSX Manager (NSX 4.x, VCF 9 NSX); the cluster VIP or one manager | Auditor role (local, LDAP or VMware Identity Manager) | `VEAT-Collector_nsx_export_…` (36 sheets) |
| `sddcm` | SDDC Manager (VCF 5.x, 9.x) | an SSO account with the VIEWER role | `VEAT-Collector_sddcm_export_…` (19 sheets) |
| `vcfa` | VCF Automation 9.x (provider) | a provider account of the System organization (`name@System`) | `VEAT-Collector_vcfa_export_…` (19 sheets) |
| `avi` | Avi Load Balancer controller cluster | a read-only role on all tenants | `VEAT-Collector_avi_export_…` (15 sheets) |
| `recovery` | VCF Protection and Recovery: the Site Recovery Manager / vSphere Replication appliance of a site | an SSO account of the site's vCenter (the same account opens the remote site) | `VEAT-Collector_recovery_export_…` (10 sheets) |
| `logs` | VCF Operations for logs (API v2, port 443 or 9543) | a local account, or `PROVIDER\user` (ActiveDirectory, vIDM) | `VEAT-Collector_logs_export_…` (11 sheets) |

```bash
veat-collector check   --source nsx -i /etc/veat-collector/nsx.csv --ca-bundle corp-ca.pem
veat-collector collect --source nsx -i /etc/veat-collector/nsx.csv -o /var/lib/veat-collector/exports --ca-bundle corp-ca.pem
veat-collector template                    # the vCenter template; the others are in examples/ and on the web page
veat-collector layout --source sddcm       # sheets and columns of a workbook
veat-collector layout --all                # every workbook as JSON (sheets, columns, column types)
```

What each workbook holds (see `docs/WORKBOOK-LAYOUT.md` for every column):

* **NSX Manager** – the manager cluster (nodes, VIP, NTP, DNS, syslog, backup and the last
  backup), compute managers, transport zones, uplink and transport node profiles (and the
  clusters they are applied to), IP pools, host transport nodes (TEP addresses, state) and edge
  nodes (form factor, placement, uplinks), edge clusters, tier-0 gateways and VRFs (HA mode,
  BGP, interfaces, neighbours, static routes, route redistribution), tier-1 gateways, segments,
  the VPC model (projects, VPCs, subnets, transit gateways, external connections, IP blocks,
  connectivity profiles), distributed and gateway firewall policies and rules, groups, NAT,
  certificates, licenses, role bindings, identity sources and the open alarms.
* **SDDC Manager** – workload domains, clusters and their distributed switches and port groups
  (NIOC, NSX transport zones), hosts (domain, cluster, addresses, hardware), network pools,
  vCenters, NSX Manager clusters, edge clusters, application virtual networks, DNS, NTP, proxy,
  depot, backup, certificate authorities, certificates, releases with their bill of materials,
  cluster images and users.
* **VCF Automation** – organizations (All Apps, VM Apps), regions, zones, Supervisors, region
  quotas per zone and their namespaces and VM classes, region storage policies, storage
  classes, VM classes, provider gateways (backing tier-0, IP spaces, outbound SNAT), IP spaces,
  edge clusters, content libraries, vCenters, NSX Managers and the organizations' identity
  providers.
* **Avi Load Balancer** – the controller cluster (nodes, VIP, DNS, NTP, backup), clouds,
  Service Engine groups and Service Engines, virtual services with VIP and FQDN, pools, networks,
  IPAM/DNS profiles, VRF contexts, certificates, authentication profiles and licenses, across all
  tenants.
* **VCF Protection and Recovery** – the Site Recovery server, its pairings, protection groups
  and their VMs, recovery plans, inventory mappings and placeholder datastores, array managers,
  and the vSphere Replication pairings and replications (RPO, point-in-time instances, last sync).
* **VCF Operations for logs** – version, cluster VIPs, NTP, authentication providers, vCenter
  integrations and their collection status, the VCF Operations integration, log forwarders,
  licenses, content packs, agent groups and user groups.

Every workbook ends with a **Health** sheet (findings with a severity: cluster or controller
state, components down, expired or expiring certificates, backups not configured or failing,
open NSX alarms, replication RPO violations, collection errors of integrations, reads that
failed) and a **MetaData** sheet. Reads an account may not do are named in one warning; reads a
release does not have are skipped (debug log). Every answer goes through the same filter
before anything else sees it: passwords, private keys, tokens and passphrases are dropped and
license keys are masked to their last group (`*****-*****-*****-*****-ABCDE`). With
`--anonymize`, ESX host names and addresses (NSX host transport nodes and TEPs, SDDC Manager
hosts), protected and replicated VM names and Avi pool member addresses are replaced with the
same pseudonyms as in the vCenter workbook.

These readers follow the products' published REST APIs; a release that answers differently
leaves the affected columns empty rather than failing the collection.

## vCenter configuration sheets

Since 1.11.0 the vCenter workbook holds 16 sheets more, between `vIPBlock` and `vHealth`, for
as-built reports: `vClusterConfig` (HA admission control and responses, APD/PDL, proactive HA,
DRS and predictive DRS, DPM, EVC, vSAN, overrides), `vClusterRule` and `vClusterGroup`,
`vClusterImage` (vLCM base image, add-on, components, firmware, compliance), `vDSConfig` and
`vDSTraffic` (uplinks, LACP, discovery protocol, health check, network I/O control shares),
`vHostConfig` (NTP, DNS, syslog, scratch, SSH and shell, timeouts, lockdown, account lockout,
power policy, TPM, encryption, host certificate, fault domain), `vVmkService` (services per
VMkernel adapter), `vNicNeighbor` (LLDP/CDP), `vSanCluster` (ESA/OSA, space efficiency,
encryption, stretched cluster, health), `vStoragePolicy` (rule sets), `vCenterConfig` and
`vCenterNode` (appliance settings, backup schedule, machine certificate, topology), `vRole`,
`vPermission` and `vDNS` (forward and reverse lookups of vCenter and every host from the
collector's resolver). They come from the same read-only session (plus the vSAN management and
storage policy endpoints, which share it); what the account may not read stays empty and is
named once in the debug log (the appliance settings and LLDP/CDP neighbours usually need more
than the Read-only role). `--exclude-configuration` (or *Configuration sheets* off on the web
page) leaves them empty. vHealth adds vSAN health that is not green, vLCM images that are not
compliant and DNS lookups that do not match.

## Anonymization

`--anonymize` replaces, consistently in every sheet:

| Data | Becomes | Where |
| --- | --- | --- |
| VM names | `vm-<12 hex>` | VM name everywhere, the VM's DNS name, VM folder and file names inside datastore paths (`Path`, disk paths, snapshot files, vFileInfo), vHealth. A VMware Cloud Director suffix ` (uuid)` is kept, so VEAT's VCD view still works. |
| VM IP addresses | prefix-preserving pseudo addresses | `Primary IP Address`, vNetwork IPv4/IPv6 |
| ESX host names | `esx-<12 hex>` (an IP used as a name is mapped like an IP) | every Host column, standalone-host names in resource pool paths, datastore host lists, dvSwitch members, vMultiPath, vHostGPU, vHostDisk, vHealth |
| ESX IP addresses | prefix-preserving pseudo addresses | vSC_VMK IP, IPv6 and gateways |
| Cloud Director (`--source vcd`) | the same rules | `vcdVM` name, primary IP, host and VM name in vCenter; `vcdVMNic` and `vcdVMDisk` VM, IP and external IP; `vcdHost`; `vcdHealth` |
| VCF Operations (`--source vcfops`) | the same rules | ESX host names and addresses: ESX appliances, endpoints, subjects (CN), *Issued to* and SANs on `vcfopsCertificate`; ESX accounts (appliance, alias, managed by) on `vcfopsPassword`; ESX components on `vcfopsPolicyComponent`; ESX hosts on `vcfopsComponent`; ESX hosts and their properties on `vcfopsInventory` and `vcfopsProperty`; `vcfopsHealth`. Appliance names (vCenter, NSX, SDDC Manager, VCF Operations and the management services) are kept. |
| Supervisor addresses | prefix-preserving pseudo addresses; a DNS name becomes `sv-<12 hex>` (ports and `https://` are kept) | vSupervisor API endpoint, API server management and cluster endpoints, API server DNS names, API servers, control plane starting IP, gateway and floating IP |

* Names are HMAC-SHA256 pseudonyms; addresses use Crypto-PAn (AES): two addresses that
  share a subnet still share it afterwards, duplicates stay duplicates, and loopback,
  APIPA, multicast and broadcast addresses are kept, so VEAT's network analysis
  (subnets, duplicate IPs, VLAN/subnet conflicts) still works on anonymized data.
* Without a key every run uses a fresh random key (pseudonyms are consistent across all
  vCenters of that run). For the same pseudonyms on every run: `veat-collector keygen >
  anon.key`, `chmod 600 anon.key`, then `--anon-key-file anon.key`.
* `--anon-map map.csv` writes the original → pseudonym table (mode 0600) so findings can
  be translated back. Keep the key and the map with the customer; never ship them with
  the exports.
* Not changed (not requested): cluster, datacenter, datastore, port group and folder
  names, annotations and custom attribute values, the vCenter name, DNS/NTP server
  addresses on vHost and vSupervisor, Supervisor and namespace names, and every network
  CIDR, IP range and IP block on the Supervisor and VPC sheets (workload network
  gateways, load balancer addresses, VPC private CIDRs, IP blocks). VEAT's VMware-appliance detection by VM name falls back to the
  guest OS when names are anonymized.

## Workbook layout — what is reproduced, and how to confirm it

The workbook follows the inventory layout VEAT imports: the same inventory sheets in the
same order, the same column headers in the same order, custom attributes and tag
categories as extra columns in their expected places, native number/date/boolean cells,
the expected units (MiB, MHz, integer MiB and %) and value conventions (resource-pool and
folder paths, `vmx-<n>` written as a number, `Anti Affinity`, `-1` for unlimited,
templates excluded from host VM counts …) and a `vMetaData` sheet that names
VEAT-Collector and its version. The two GPU sheets and the eleven Supervisor and VPC
sheets sit between `vFileInfo` and `vHealth`, and vNIC has six columns more (adapter model,
vendor and PCI IDs, before the VI SDK columns); importers that do not know them skip them
(VEAT ignores unknown sheets and columns). VEAT 1.5.0 reads the
workbook and a ZIP of the `VEAT-Collector_tab<sheet>.csv` files, and shows the collector
version (tested). VEAT 1.4.0 reads the workbook too, but shows no tool version and does
not recognise the CSV file names.

Areas that are computed rather than read from vCenter can differ in detail: vHealth
message wording, `Internal Sort Column`, `VMRef`, and the naming of tag columns. The
`docs/WORKBOOK-LAYOUT.md` reference lists every column and these notes. To verify against your
environment, export one vCenter with your existing inventory tool and compare:

```bash
veat-collector compare <reference-export>.xlsx <collector-export>.xlsx --values
```

It reports missing/extra/misordered columns per sheet and, with `--values`, every column
whose values differ (live counters such as CPU usage are ignored). The collector's own
additions (the GPU and Supervisor/VPC sheets, vNIC's model and PCI ID columns) are listed
but not counted as differences. Send the report and the layout can be aligned in a point
release.

## Rebuilding from source (optional)

The prebuilt binary is all you need. To rebuild it (for example after a change):

```bash
./scripts/build-from-source.sh          # offline: uses source/vendor, writes bin/veat-collector
```

This needs a Rust toolchain ≥ 1.88 and a C compiler on the build machine (the `ring`
crypto crate compiles a little C and assembly; on Photon OS:
`tdnf install -y gcc binutils glibc-devel linux-api-headers`, Rust from `rustup`). All
crates come from `source/vendor`, so the build itself needs no internet access (tested
with networking disabled and an empty cargo cache). The release binary was built with
Rust 1.97 and zig as linker (`--glibc217`) so that it runs on glibc 2.17 and newer.

## Files written per server (vCenter, Cloud Director site, VCF Operations or any other source)

| File | Content |
| --- | --- |
| `VEAT-Collector_export_all_<vCenter>_YYYY-MM-DD_HH.MM.SS.xlsx` | The export (57 sheets: 27 inventory sheets, 2 GPU sheets, the host storage devices, 11 Supervisor/VPC sheets and, since 1.11.0, 16 configuration sheets). `<vCenter>` is named like the folder: the `fqdn` (or `ip`) of the list, plus `_<port>` when not 443. Before 1.8.1 the name had no `<vCenter>`. |
| `VEAT-Collector_export_all_<vCenter>_YYYY-MM-DD_HH.MM.SS_csv/VEAT-Collector_tab<sheet>.csv` | With `--csv`: one CSV per sheet (1.0.0 wrote them to `csv/`). The CSV files keep their names so that VEAT recognises each sheet. |
| `VEAT-Collector_vcd_export_<Cloud Director>_YYYY-MM-DD_HH.MM.SS.xlsx` | A Cloud Director collection (`--source vcd`, 48 sheets; with `--csv`, `VEAT-Collector_tab<sheet>.csv` in `…_csv/`). |
| `VEAT-Collector_vcfops_export_<VCF Operations>_YYYY-MM-DD_HH.MM.SS.xlsx` | A VCF Operations collection (`--source vcfops`, 25 sheets; with `--csv`, `VEAT-Collector_tab<sheet>.csv` in `…_csv/`). |
| `VEAT-Collector_<source>_export_<server>_YYYY-MM-DD_HH.MM.SS.xlsx` | An NSX Manager, SDDC Manager, VCF Automation, Avi, Protection and Recovery or VCF Operations for logs collection (`--source nsx|sddcm|vcfa|avi|recovery|logs`; with `--csv`, `VEAT-Collector_tab<sheet>.csv` in `…_csv/`). |
| `veat-collector-debug.log` | Debug log (appended on every run, uploads and retention included). |
| `collection-summary.json` | Status, counts, timings, warnings, account and whether it has the Read-only role. |

Workbooks and CSV folders are written as `*.partial` and renamed when complete, so a file
named `.xlsx` (or a folder named `_csv`) is always whole.
