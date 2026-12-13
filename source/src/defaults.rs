//! Default values shared by the command line and the web form.

pub const PARALLEL: usize = 50;
pub const TIMEOUT: u64 = 600;
pub const VM_BATCH: usize = 100;
pub const VM_PARALLEL: usize = 4;
pub const HEALTH_DISK_FREE: i64 = 10;
pub const HEALTH_DATASTORE_FREE: i64 = 10;
pub const HEALTH_VCPU_PER_CORE: f64 = 8.0;
pub const HEALTH_VMS_PER_DATASTORE: i64 = 64;
/// VCF Operations: days before a certificate expires when it is reported.
pub const CERT_WARN_DAYS: u32 = 30;
/// VCF Operations: days before a password expires when it is reported.
pub const PASSWORD_WARN_DAYS: u32 = 14;
