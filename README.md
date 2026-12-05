# VEAT Collector 1.0.0

Collects the inventory of up to 50 vCenter Servers at the same time and writes, for each
one, an **RVTools 4.8.2-layout export** (`RVTools_export_all_<date>.xlsx`) that VEAT
imports like a real RVTools file. Written in Rust; one self-contained binary for
Photon OS (no Python, no OpenSSL, no Windows).

```
veat-collector collect -i vcenters.csv -o /var/lib/veat-collector/exports
```

```
exports/
├── vcenter01.example.local/
│   ├── RVTools_export_all_2026-12-05_09.14.03.xlsx   ← import this into VEAT
│   ├── veat-collector-debug.log                       ← per-vCenter debug log
│   ├── collection-summary.json                        ← counts, timings, warnings
│   └── csv/RVTools_tabvInfo.csv …                     ← only with --csv
├── vcenter02.example.local/ …
└── veat-collector-summary_2026-12-05_09.15.40.csv     ← one line per vCenter
```

## Contents of this release

| Path | What it is |
| --- | --- |
| `bin/veat-collector` | Prebuilt x86_64 binary. Needs only glibc ≥ 2.17 (Photon OS 3, 4 and 5 all qualify); TLS is built in (rustls), so no OpenSSL. |
| `install.sh`, `uninstall.sh` | Installer for Photon OS (works offline; nothing is downloaded). |
| `examples/vcenters.csv` | CSV template. |
| `docs/RVTOOLS-LAYOUT.md` | Every sheet and column written, and how faithful each area is. |
| `source/` | Full source with **every Rust dependency vendored** (`source/vendor`), so the binary can be rebuilt with no internet access. |
| `scripts/build-from-source.sh` | Rebuilds `bin/veat-collector` from `source/` (offline). |
| `SHA256SUMS` | Checksums of the files above. |

## Install on Photon OS

```bash
tar xzf veat-collector-1.0.0.tar.gz
cd veat-collector-1.0.0
sudo ./install.sh            # verifies checksums and glibc, installs to /opt/veat-collector
veat-collector --version
```

The installer puts the binary in `/opt/veat-collector/releases/1.0.0` (with a `current`
link and `/usr/local/bin/veat-collector`), creates `/etc/veat-collector/vcenters.csv`
(mode 0600, never overwritten) and `/var/lib/veat-collector/exports`. Nothing is
downloaded, so the same bundle works online and offline. `sudo ./uninstall.sh` removes
the program; add `--purge` to also remove `/etc/veat-collector` and the exports.

Without root you can run `bin/veat-collector` straight from the extracted folder.

## The vCenter list (CSV)

```csv
fqdn,ip,username,password
vcenter01.example.local,10.0.0.10,svc-rvtools@vsphere.local,ChangeMe!
vcenter02.example.local,,EXAMPLE\svc-rvtools,"pass,with,commas"
```

* `fqdn` – the vCenter name. It is used for TLS (certificate name), for the per-vCenter
  directory and for the *VI SDK Server* column, exactly as RVTools uses the name you type.
* `ip` – optional. When set, the collector connects to this address while still
  presenting the FQDN, so DNS is not needed. When `fqdn` is empty, the IP is used for
  everything.
* `username`, `password` – the read-only account (see below). Quote a password that
  contains commas or quotes (`"a,b"`, `"say ""hi"""`). Spaces are kept.
* `port` – optional extra column (default 443).
* Lines starting with `#` are ignored; `;` is accepted as separator.

The file holds passwords: keep it `chmod 600` (the collector warns otherwise). Passwords
never appear in logs, summaries or exports.

## The account: administrator-level visibility, read-only privileges

Create one service account and give it the built-in **Read-only** role on the whole
inventory:

1. vSphere Client → *Administration → Access Control → Global Permissions → Add*.
2. User: the service account (SSO or AD). Role: **Read-only**. Tick **Propagate to children**.

A global permission covers every vCenter in the SSO domain and also the tag service
(needed for the tag columns). A permission on each vCenter's root object with *Propagate
to children* works too.

Before collecting, the collector checks the account's effective privileges on the root
folder (`AuthorizationManager.FetchUserPrivilegeOnEntities`):

* privileges beyond the Read-only role (`System.Anonymous`, `System.View`, `System.Read`)
  → the vCenter is **refused** with a clear message listing them. Override with
  `--allow-write-privileges` only if you must (it is logged).
* `Global.Licenses`, `Datastore.Browse`, `StorageProfile.View` and `Cns.Searchable` are
  tolerated: they only *read* (RVTools uses the first two for vLicense and vFileInfo).
* no `System.Read` on the root → warning: the export would be incomplete.

As with RVTools and the Read-only role, **vLicense** and *Assigned License(s)* stay empty
(they need `Global.Licenses`) and **vFileInfo** stays empty (it needs `Datastore.Browse`
and `--get-file-info`).

Run `veat-collector check -i vcenters.csv` to test reachability, login and privileges of
every vCenter without collecting anything.

## Collecting

```bash
veat-collector collect -i /etc/veat-collector/vcenters.csv -o /var/lib/veat-collector/exports
```

| Option | Default | Purpose |
| --- | --- | --- |
| `-p, --parallel N` | 50 | vCenters collected at the same time (1–50). More rows than that are queued. |
| `--ca-bundle FILE` | – | Trust the vCenter VMCA root (download `https://<vcenter>/certs/download.zip`, use the `.0` / PEM file). Repeatable. |
| `--bypass-ssl-check` | off | Skip certificate checks (like RVTools 4.8 `-BypassSSLCheck`). Certificates are verified by default, as in RVTools 4.8.1+. |
| `--csv` | off | Also write RVTools "Export all to csv" files (`RVTools_tab<sheet>.csv`). |
| `--anonymize` | off | See *Anonymization*. |
| `--exclude-tags`, `--exclude-custom-annotations` | off | Same as the RVTools switches. |
| `--get-file-info` | off | Fill vFileInfo by browsing every datastore (RVTools `-GetFileInfo`; needs `Datastore.Browse`; slow). |
| `--utc` | off | Timestamps in UTC instead of this machine's local time (RVTools writes local time). Photon OS usually runs in UTC: to match the time zone of the Windows machine RVTools would run on, start the collector with e.g. `TZ=Asia/Riyadh veat-collector collect …`. |
| `--timeout S` | 600 | Per-request timeout. |
| `--use-env-proxy` | off | Honour `HTTPS_PROXY`/`NO_PROXY` (by default vCenters are reached directly). |
| `--vm-batch`, `--vm-parallel` | 100, 4 | VMs per request and requests in flight per vCenter. |
| `-q, --quiet` | off | Only warnings, errors and the summary on screen (the debug logs are always complete). |

Exit code: `0` all vCenters collected, `2` at least one failed, `1` invalid input.

### Speed

Everything is read with the vSphere PropertyCollector in bulk (container views, paged
`RetrievePropertiesEx`), not object by object: a 1,250-VM simulated vCenter took 36 SOAP calls in total.
VMs are fetched in batches with several requests in flight and streamed straight into
the workbook in name order, so memory stays flat however large the vCenter is.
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
* `the account is not read-only: it holds 475 privilege(s) beyond the Read-only role (…)`
* `VM web01 (vm-123) could not be read and is missing from the export: …` (one bad VM never
  loses the rest: a failing batch is retried VM by VM)

For support, `VEAT_COLLECTOR_TRACE=1 veat-collector collect …` also writes the raw SOAP
responses (never the requests, which carry the password) into the debug log.

## Anonymization

`--anonymize` replaces, consistently in every sheet:

| Data | Becomes | Where |
| --- | --- | --- |
| VM names | `vm-<12 hex>` | VM name everywhere, the VM's DNS name, VM folder and file names inside datastore paths (`Path`, disk paths, snapshot files, vFileInfo), vHealth. A VMware Cloud Director suffix ` (uuid)` is kept, so VEAT's VCD view still works. |
| VM IP addresses | prefix-preserving pseudo addresses | `Primary IP Address`, vNetwork IPv4/IPv6 |
| ESX host names | `esx-<12 hex>` (an IP used as a name is mapped like an IP) | every Host column, standalone-host names in resource pool paths, datastore host lists, dvSwitch members, vMultiPath, vHealth |
| ESX IP addresses | prefix-preserving pseudo addresses | vSC_VMK IP, IPv6 and gateways |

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
  addresses on vHost. VEAT's VMware-appliance detection by VM name falls back to the
  guest OS when names are anonymized.

## Identical to RVTools — what that means, and how to confirm it

The workbook reproduces the RVTools **4.8.2** layout as documented by Dell (RVTools
documentation, September 2, 2026): the same 27 sheets in the same order, the same column
headers in the same order, custom attributes and tag categories as extra columns where
RVTools puts them, native number/date/boolean cells, the same units (MiB, MHz, integer
MiB and %), the RVTools value conventions (resource-pool and folder paths, `vmx-<n>`
written as a number, `Anti Affinity`, `-1` for unlimited, templates excluded from host
VM counts …), a `vMetaData` sheet (`4.8` / `4.8.2.1`) and the RVTools file name. VEAT
1.4.0's own importer reads it without changes (tested).

Areas RVTools computes itself rather than reading from vCenter can differ in detail:
vHealth message wording, `Internal Sort Column`, `VMRef`, and the naming of tag columns.
`docs/RVTOOLS-LAYOUT.md` lists every column and these notes. To verify against your
environment, run RVTools once against one vCenter and compare:

```bash
veat-collector compare RVTools_export_all_<rvtools>.xlsx RVTools_export_all_<collector>.xlsx --values
```

It reports missing/extra/misordered columns per sheet and, with `--values`, every column
whose values differ (live counters such as CPU usage are ignored). Send the report and
the layout can be aligned in a point release.

## Rebuilding from source (optional)

The prebuilt binary is all you need. To rebuild it (for example after a change):

```bash
./scripts/build-from-source.sh          # offline: uses source/vendor, writes bin/veat-collector
```

This needs a Rust toolchain ≥ 1.85 and a C compiler on the build machine (the `ring`
crypto crate compiles a little C and assembly; on Photon OS:
`tdnf install -y gcc binutils glibc-devel linux-api-headers`, Rust from `rustup`). All
crates come from `source/vendor`, so the build itself needs no internet access (tested
with networking disabled and an empty cargo cache). The release binary was built with
Rust 1.97 and zig as linker (`--glibc217`) so that it runs on glibc 2.17 and newer.

## Files written per vCenter

| File | Content |
| --- | --- |
| `RVTools_export_all_YYYY-MM-DD_HH.MM.SS.xlsx` | The export (27 sheets). |
| `csv/RVTools_tab<sheet>.csv` | With `--csv`: one CSV per sheet, RVTools naming. |
| `veat-collector-debug.log` | Debug log (appended on every run). |
| `collection-summary.json` | Status, counts, timings, warnings, account, privilege verdict. |

Workbooks are written to `*.xlsx.partial` and renamed when complete, so a file named
`.xlsx` is always whole.
