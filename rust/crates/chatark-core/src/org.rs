//! 组织元数据 sidecar（chatark.json）原子读写。

use crate::error::{CoreError, CoreResult};
use chatark_shared::{OrgMeta, OrgMetaPatch, ORG_SIDECAR};
use std::io::Write;
use std::path::Path;

/// 读取对话目录内的 chatark.json；缺失或损坏时回退空默认值。
pub fn read_org_meta(conv_dir: &Path) -> OrgMeta {
    let path = conv_dir.join(ORG_SIDECAR);
    let Ok(raw) = std::fs::read_to_string(path) else {
        return OrgMeta::default();
    };
    serde_json::from_str::<OrgMeta>(&raw).unwrap_or_default()
}

/// 合并并原子写入 chatark.json。
pub fn update_org_meta(conv_dir: &Path, patch: &OrgMetaPatch) -> CoreResult<OrgMeta> {
    let mut current = read_org_meta(conv_dir);
    if let Some(pinned) = patch.pinned {
        current.pinned = pinned;
    }
    if let Some(favorite) = patch.favorite {
        current.favorite = favorite;
    }
    if let Some(archived) = patch.archived {
        current.archived = archived;
    }
    if let Some(ref tags) = patch.tags {
        current.tags = tags.clone();
    }
    write_org_meta(conv_dir, &current)?;
    Ok(current)
}

/// 原子写入完整 OrgMeta。
pub fn write_org_meta(conv_dir: &Path, org: &OrgMeta) -> CoreResult<()> {
    let target = conv_dir.join(ORG_SIDECAR);
    let tmp = conv_dir.join(format!(".{ORG_SIDECAR}.{}.tmp", std::process::id()));
    let json = serde_json::to_string_pretty(org).map_err(|e| CoreError::Parse(e.to_string()))?;
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(json.as_bytes())?;
        f.write_all(b"\n")?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, &target)?;
    Ok(())
}
