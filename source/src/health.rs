//! vHealth rows. RVTools derives these itself; the checks and wording follow the
//! RVTools 4.8.2 documentation ("There are 24 possible Health Check messages").

#[derive(Clone, Debug)]
pub struct Thresholds {
    /// Guest filesystem free-space warning (%).
    pub disk_free_pct: i64,
    /// Datastore free-space warning (%).
    pub ds_free_pct: i64,
    /// Running vCPUs per physical core on a host.
    pub vcpu_per_core: f64,
    /// VMs per datastore.
    pub vms_per_ds: i64,
    /// Host certificate expiry warning (days).
    pub cert_days: i64,
}

impl Default for Thresholds {
    fn default() -> Self {
        Thresholds { disk_free_pct: 10, ds_free_pct: 10, vcpu_per_core: 8.0, vms_per_ds: 64, cert_days: 30 }
    }
}

#[derive(Default)]
pub struct Health {
    pub rows: Vec<(String, String, String)>,
}

impl Health {
    pub fn add(&mut self, name: &str, message: String, kind: &str) {
        self.rows.push((name.to_string(), message, kind.to_string()));
    }
}
