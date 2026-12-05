# Changelog

## 1.1.0 (2026-12-05)

Web service.

- `veat-collector serve`: HTTPS web page in the VCF Operations (Clarity) look, installed
  as `veat-collector-web.service` (port 8443, account `veat-collector`, hardened unit).
  - Browse the exports, view logs and summaries, download single files, a folder as ZIP,
    or the latest export of every vCenter in one ZIP (streamed, no temporary copy).
  - Start collections with every `collect` option (and connection tests with `check`),
    follow progress and logs live, stop a run cleanly; run history.
  - Upload and manage vCenter lists (validated, passwords never shown or downloadable),
    CA certificates, the web certificate, the anonymization key and maps; compare with an
    RVTools export; browse the workbook layout.
  - One administrator (scrypt), sessions with idle and absolute timeouts, CSRF tokens,
    sign-in throttling, Content-Security-Policy; self-signed certificate created by the
    binary itself (no openssl).
- `web-password` and `web-cert` sub-commands; installer sets up the service, the account,
  the certificate, the password and the iptables rule (`--port`, `--no-web`,
  `--no-firewall`, `--cert-name`, `-y`); uninstaller removes them.
- `--timezone ZONE` (built-in time zone data); `--utc` kept.
- CSV files of a run now go to `RVTools_export_all_<date>_csv/`, next to the workbook of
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
