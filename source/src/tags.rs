//! vSphere tags through the vSphere Automation (CIS) REST API.

use crate::log::Log;
use crate::rest::{urlenc, Rest};
use anyhow::Result;
use futures::stream::{self, StreamExt};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

pub type TagMap = HashMap<String, BTreeMap<String, Vec<String>>>;

fn ids(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default()
}

pub async fn fetch(api: &Rest, log: &Log) -> Result<TagMap> {
    let (cat_list, tag_list, cat_item, tag_item, assoc) = if api.legacy {
        (
            "/rest/com/vmware/cis/tagging/category",
            "/rest/com/vmware/cis/tagging/tag",
            "/rest/com/vmware/cis/tagging/category/id:",
            "/rest/com/vmware/cis/tagging/tag/id:",
            "/rest/com/vmware/cis/tagging/tag-association?~action=list-attached-objects-on-tags",
        )
    } else {
        (
            "/api/cis/tagging/category",
            "/api/cis/tagging/tag",
            "/api/cis/tagging/category/",
            "/api/cis/tagging/tag/",
            "/api/cis/tagging/tag-association?action=list-attached-objects-on-tags",
        )
    };
    async {
        let cats = ids(&api.get(cat_list).await?);
        let tags = ids(&api.get(tag_list).await?);
        log.debug(format!("tags: {} categories, {} tags", cats.len(), tags.len()));
        let cat_names: HashMap<String, String> = stream::iter(cats)
            .map(|id| {
                let api = &api;
                async move {
                    let v = api.get(&format!("{cat_item}{}", urlenc(&id))).await.ok()?;
                    Some((id, v.get("name")?.as_str()?.to_string()))
                }
            })
            .buffer_unordered(16)
            .filter_map(|x| async move { x })
            .collect()
            .await;
        let tag_info: HashMap<String, (String, String)> = stream::iter(tags.clone())
            .map(|id| {
                let api = &api;
                async move {
                    let v = api.get(&format!("{tag_item}{}", urlenc(&id))).await.ok()?;
                    Some((id, (v.get("name")?.as_str()?.to_string(), v.get("category_id")?.as_str()?.to_string())))
                }
            })
            .buffer_unordered(16)
            .filter_map(|x| async move { x })
            .collect()
            .await;
        let mut out: TagMap = HashMap::new();
        for chunk in tags.chunks(200) {
            let v = api.post(assoc, &serde_json::json!({ "tag_ids": chunk })).await?;
            for item in v.as_array().cloned().unwrap_or_default() {
                let tid = item.get("tag_id").and_then(|x| x.as_str()).unwrap_or("");
                let Some((tname, cid)) = tag_info.get(tid) else { continue };
                let cname = cat_names.get(cid).cloned().unwrap_or_else(|| cid.clone());
                for o in item.get("object_ids").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                    if let Some(oid) = o.get("id").and_then(|x| x.as_str()) {
                        let e = out.entry(oid.to_string()).or_default().entry(cname.clone()).or_default();
                        if !e.contains(tname) {
                            e.push(tname.clone());
                        }
                    }
                }
            }
        }
        for m in out.values_mut() {
            for v in m.values_mut() {
                v.sort();
            }
        }
        Ok::<TagMap, anyhow::Error>(out)
    }
    .await
}
