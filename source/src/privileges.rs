//! Verifies that the collection account is read-only and sees the whole inventory.

use crate::vim::{MoRef, Vim};
use anyhow::Result;

/// The privileges of the built-in "Read-only" role.
pub const READ_ONLY: &[&str] = &["System.Anonymous", "System.View", "System.Read"];

/// Extra privileges tolerated because they only read data (vLicense, vFileInfo, storage policies):
/// Global.Licenses (vLicense, Assigned License(s)) and Datastore.Browse (vFileInfo).
pub const TOLERATED: &[&str] = &["Global.Licenses", "Datastore.Browse", "StorageProfile.View", "Cns.Searchable"];

/// Privileges probed when the full list cannot be fetched: holding any of them means the account can change things.
const WRITE_PROBES: &[&str] = &[
    "VirtualMachine.Interact.PowerOn",
    "VirtualMachine.Inventory.Delete",
    "VirtualMachine.Config.Settings",
    "VirtualMachine.State.CreateSnapshot",
    "Host.Config.Maintenance",
    "Host.Config.Network",
    "Datastore.DeleteFile",
    "Datastore.AllocateSpace",
    "Network.Assign",
    "Resource.AssignVMToPool",
    "Folder.Create",
    "Global.Settings",
    "Authorization.ModifyPermissions",
    "Sessions.TerminateSession",
];

pub struct PrivCheck {
    pub method: &'static str,
    pub privileges: Vec<String>,
    pub extra: Vec<String>,
    pub tolerated: Vec<String>,
    pub can_read_root: bool,
}

impl PrivCheck {
    pub fn read_only(&self) -> bool {
        self.extra.is_empty()
    }
}

pub async fn check(vim: &Vim, root: &MoRef, user: &str, session_key: &str) -> Result<PrivCheck> {
    let am = vim.sc.read().unwrap().authorization_manager.clone().ok_or_else(|| anyhow::anyhow!("no AuthorizationManager"))?;
    let args = format!("{}<userName>{}</userName>", root.xml("entities"), crate::xml::esc(user));
    match vim.invoke("FetchUserPrivilegeOnEntities", &am, &args).await {
        Ok(rv) => {
            let mut privs: Vec<String> = rv.iter().flat_map(|r| r.all("privileges").map(|p| p.text.clone())).collect();
            privs.sort();
            privs.dedup();
            let extra: Vec<String> = privs
                .iter()
                .filter(|p| !READ_ONLY.contains(&p.as_str()) && !TOLERATED.contains(&p.as_str()))
                .cloned()
                .collect();
            let tolerated: Vec<String> = privs.iter().filter(|p| TOLERATED.contains(&p.as_str())).cloned().collect();
            let can_read_root = privs.iter().any(|p| p == "System.Read");
            Ok(PrivCheck { method: "FetchUserPrivilegeOnEntities", privileges: privs, extra, tolerated, can_read_root })
        }
        Err(e) => {
            vim.log.debug(format!("FetchUserPrivilegeOnEntities unavailable ({e}); probing with HasPrivilegeOnEntities"));
            let mut ids = vec!["System.Read"];
            ids.extend(WRITE_PROBES);
            let mut args = root.xml("entity");
            args.push_str(&format!("<sessionId>{}</sessionId>", crate::xml::esc(session_key)));
            for p in &ids {
                args.push_str(&format!("<privId>{p}</privId>"));
            }
            let rv = vim.invoke("HasPrivilegeOnEntities", &am, &args).await?;
            let mut granted = Vec::new();
            for r in &rv {
                for pa in r.all("privAvailability") {
                    if pa.b("isGranted") == Some(true) {
                        granted.push(pa.string("privId").unwrap_or_default());
                    }
                }
            }
            let can_read_root = granted.iter().any(|p| p == "System.Read");
            let extra: Vec<String> = granted.iter().filter(|p| p.as_str() != "System.Read").cloned().collect();
            Ok(PrivCheck { method: "HasPrivilegeOnEntities", privileges: granted, extra, tolerated: Vec::new(), can_read_root })
        }
    }
}
