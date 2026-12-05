# Changelog

## 1.0.0 (2026-12-05)

First release.

- Collects vCenter inventory with the vSphere Web Services API (PropertyCollector bulk
  retrieval, container views, paged `RetrievePropertiesEx`) and writes one RVTools 4.8.2-layout
  workbook per vCenter: 27 sheets, RVTools column order and names, custom attributes and
  vSphere tags (vSphere Automation API) as dynamic columns, native cell types, RVTools file name.
- Up to 50 vCenters at the same time (`--parallel`), input from a CSV (fqdn, ip, username,
  password [, port]); one output directory per vCenter with the workbook, a debug log and
  `collection-summary.json`; a run summary CSV.
- Read-only enforcement: the account's effective privileges on the root folder are checked;
  anything beyond the Read-only role stops the collection unless `--allow-write-privileges`.
- TLS verified by default (`--ca-bundle` for the VMCA root, `--bypass-ssl-check` to skip),
  `ip` column to connect without DNS while keeping the FQDN for TLS.
- Anonymization of VM names, VM IPs, ESX host names and ESX IPs (`--anonymize`): HMAC-SHA256
  pseudonyms and prefix-preserving Crypto-PAn addresses; optional key file and private map.
- Optional `--csv` (RVTools "Export all to csv" files), `--get-file-info` (vFileInfo + zombie
  checks), `--exclude-tags`, `--exclude-custom-annotations`, `--utc`.
- `check` (connectivity, login, privileges), `compare` (layout/value diff against a real RVTools
  export), `layout`, `template`, `keygen` sub-commands.
- Prebuilt x86_64 binary for glibc 2.17+ (all Photon OS releases), no OpenSSL; full source with
  vendored crates for offline rebuilds.
