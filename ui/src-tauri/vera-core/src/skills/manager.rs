//! Immutable, content-addressed packages. The only commit point is replacement
//! of registry.json; a process crash can leave an orphan, never half a skill.
use super::{Skill, BUILTIN};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};
type Result<T> = std::result::Result<T, String>;
pub(crate) const MAX_FILES: usize = 32;
pub(crate) const MAX_SKILL_BYTES: usize = 64 * 1024;
pub(crate) const MAX_RESOURCE_BYTES: usize = 256 * 1024;
pub(crate) const MAX_PACKAGE_BYTES: usize = 1024 * 1024;
const MAX_REGISTRY: usize = 2 * 1024 * 1024;
const MAX_SKILLS: usize = 128;
const MANIFEST: &str = "manifest.json";
static WRITER: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
pub(crate) struct Source {
    pub kind: String,
    pub repository: String,
    pub revision: String,
    pub path: String,
    #[serde(default)]
    pub reference: String,
}
#[derive(Clone, Debug, Default)]
pub(crate) struct Package {
    pub source: Source,
    pub files: BTreeMap<String, Vec<u8>>,
    pub warnings: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Version {
    skill: Skill,
    source: Source,
    warnings: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    current: Version,
    previous: Option<Version>,
    enabled: bool,
}
#[derive(Serialize, Deserialize)]
struct Registry {
    format: u8,
    generation: String,
    skills: BTreeMap<String, Entry>,
}
impl Default for Registry {
    fn default() -> Self {
        Self {
            format: 1,
            generation: String::new(),
            skills: BTreeMap::new(),
        }
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Blob {
    size: usize,
    sha256: String,
}
type Manifest = BTreeMap<String, Blob>;
struct Pending {
    token: String,
    profile: PathBuf,
    operation: String,
    id: String,
    before: String,
    package: Option<Package>,
    created: Instant,
}
#[derive(Default)]
pub(crate) struct Manager {
    pending: Mutex<VecDeque<Pending>>,
}

pub(super) fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn hex(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}
fn component(s: &str) -> bool {
    let base = s.split('.').next().unwrap_or("").to_ascii_lowercase();
    !s.is_empty()
        && s.len() <= 128
        && !s.starts_with('.')
        && !s.ends_with(['.', ' '])
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' '))
        && !matches!(base.as_str(), "aux" | "con" | "nul" | "prn")
        && !["com", "lpt"].iter().any(|prefix| {
            base.strip_prefix(prefix).is_some_and(|n| {
                matches!(
                    n,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        })
}
pub(super) fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && component(s)
        && !s.starts_with('-')
        && !s.ends_with('-')
        && !s.contains("--")
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
pub(crate) fn valid_path(path: &str) -> bool {
    if path.len() > 220 || path.split('/').count() > 8 || !path.split('/').all(component) {
        return false;
    }
    if path == "SKILL.md" {
        return true;
    }
    if !path.contains('/') {
        let p = path.to_ascii_uppercase();
        let p = p
            .strip_suffix(".MD")
            .or_else(|| p.strip_suffix(".TXT"))
            .unwrap_or(&p);
        return matches!(p, "LICENSE" | "COPYING" | "NOTICE");
    }
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    (path.starts_with("references/") && matches!(ext.as_str(), "md" | "txt" | "json" | "csv"))
        || (path.starts_with("assets/") && matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp"))
}
fn validate_source(src: &Source) -> Result<()> {
    match src.kind.as_str() {
        "local"
            if [&src.repository, &src.revision, &src.path, &src.reference]
                .iter()
                .all(|s| s.is_empty()) =>
        {
            Ok(())
        }
        "github"
            if super::github::valid_source(
                &src.repository,
                &src.revision,
                &src.path,
                &src.reference,
            ) =>
        {
            Ok(())
        }
        _ => Err("invalid_skill_source".into()),
    }
}
fn validate_file(path: &str, b: &[u8]) -> Result<()> {
    if !valid_path(path)
        || b.len()
            > if path == "SKILL.md" {
                MAX_SKILL_BYTES
            } else {
                MAX_RESOURCE_BYTES
            }
    {
        return Err("invalid_skill_file".into());
    }
    if path.starts_with("assets/") {
        let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        let good = match ext.as_str() {
            "png" => b.starts_with(b"\x89PNG\r\n\x1a\n"),
            "jpg" | "jpeg" => b.starts_with(&[255, 216, 255]),
            "webp" => b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP"),
            _ => false,
        };
        if !good {
            return Err("invalid_skill_asset".into());
        }
    } else {
        let text = std::str::from_utf8(b).map_err(|_| "invalid_skill_encoding")?;
        if text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        {
            return Err("invalid_skill_encoding".into());
        }
    }
    Ok(())
}
fn fingerprint(m: &Manifest) -> String {
    hash(&serde_json::to_vec(m).expect("serializable manifest"))
}
fn validate_package(p: &Package) -> Result<(Version, Manifest)> {
    validate_source(&p.source)?;
    if p.files.len() > MAX_FILES
        || p.files
            .values()
            .try_fold(0usize, |sum, b| sum.checked_add(b.len()))
            .is_none_or(|n| n > MAX_PACKAGE_BYTES)
    {
        return Err("skill_package_too_large".into());
    }
    let mut m = Manifest::new();
    let mut names = BTreeSet::new();
    for (path, b) in &p.files {
        validate_file(path, b)?;
        if !names.insert(path.to_lowercase()) {
            return Err("skill_path_collision".into());
        }
        m.insert(
            path.clone(),
            Blob {
                size: b.len(),
                sha256: hash(b),
            },
        );
    }
    let s = p.files.get("SKILL.md").ok_or("missing_skill_file")?;
    let mut skill = super::parse(
        std::str::from_utf8(s).map_err(|_| "invalid_skill_encoding")?,
        "",
        &p.source.kind,
    )
    .ok_or("invalid_skill_metadata")?;
    skill.revision = fingerprint(&m);
    skill.resources = m
        .keys()
        .filter(|s| s.starts_with("references/") || s.starts_with("assets/"))
        .cloned()
        .collect();
    skill.instructions.clear();
    let mut warnings: Vec<String> = p
        .warnings
        .iter()
        .filter(|w| {
            !w.is_empty() && w.len() <= 80 && w.bytes().all(|c| c.is_ascii_lowercase() || c == b'_')
        })
        .take(16)
        .cloned()
        .collect();
    if skill.allowed_tools.iter().any(|s| !super::known_tool(s)) {
        warnings.push("unknown_tools_ignored".into());
    }
    if !skill.compatibility.is_empty() {
        warnings.push("review_compatibility".into());
    }
    warnings.sort();
    warnings.dedup();
    Ok((
        Version {
            skill,
            source: p.source.clone(),
            warnings,
        },
        m,
    ))
}
fn root(profile: &Path) -> Result<PathBuf> {
    if !profile.is_absolute() {
        return Err("invalid_profile".into());
    }
    let p = profile.parent().ok_or("invalid_profile")?;
    safe_existing(p)?;
    Ok(p.join("skills-state"))
}
pub(super) fn safe_existing(path: &Path) -> Result<()> {
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("invalid_skill_path".into());
    }
    for ancestor in path.ancestors() {
        let m = fs::symlink_metadata(ancestor).map_err(|_| "skill_path_unreadable")?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if m.file_attributes() & 0x400 != 0 {
                return Err("unsafe_skill_path".into());
            }
        }
        if m.is_symlink() {
            return Err("unsafe_skill_path".into());
        }
    }
    Ok(())
}
fn dir(path: &Path) -> Result<()> {
    if !path.try_exists().map_err(|_| "skill_path_unreadable")? {
        let parent = path.parent().ok_or("invalid_skill_path")?;
        #[cfg(windows)]
        let _guards = crate::tools::local_path::pin_directory_tree(parent)
            .map_err(|_| "unsafe_skill_path")?;
        #[cfg(not(windows))]
        safe_existing(parent)?;
        fs::create_dir(path).map_err(|_| "skill_write_failed")?;
    }
    safe_existing(path)?;
    if !path.is_dir() {
        return Err("invalid_skill_path".into());
    }
    Ok(())
}
fn bounded(path: &Path, limit: usize) -> Result<Vec<u8>> {
    safe_existing(path)?;
    #[cfg(windows)]
    let f = {
        let path = crate::tools::local_path::local_path(path.to_str().ok_or("invalid_skill_path")?)
            .ok_or("invalid_skill_path")?;
        crate::tools::local_path::open_local(&path, true)
    };
    #[cfg(not(windows))]
    let f = File::open(path);
    let f = f.map_err(|_| "skill_file_unreadable")?;
    let meta = f.metadata().map_err(|_| "skill_file_unreadable")?;
    if !meta.is_file() || meta.len() > limit as u64 {
        return Err("invalid_skill_file".into());
    }
    let mut b = Vec::new();
    f.take(limit as u64 + 1)
        .read_to_end(&mut b)
        .map_err(|_| "skill_file_unreadable")?;
    if b.len() > limit {
        return Err("skill_package_too_large".into());
    }
    Ok(b)
}
fn verify_version(id: &str, v: &Version) -> Result<()> {
    if !valid_id(id)
        || id != v.skill.name
        || !hex(&v.skill.digest, 64)
        || BUILTIN.iter().any(|(name, _)| *name == id)
        || !hex(&v.skill.revision, 64)
        || v.skill.source != v.source.kind
    {
        return Err("corrupt_skill_registry".into());
    }
    validate_source(&v.source)
}
fn registry(r: &Path) -> Result<Registry> {
    let f = r.join("registry.json");
    if !r.try_exists().map_err(|_| "skill_registry_unreadable")? {
        return Ok(Registry::default());
    }
    safe_existing(r)?;
    if !f.try_exists().map_err(|_| "skill_registry_unreadable")? {
        // A crash before publishing a first package can legitimately leave objects without a registry.
        return Ok(Registry::default());
    }
    let reg: Registry = serde_json::from_slice(&bounded(&f, MAX_REGISTRY)?)
        .map_err(|_| "corrupt_skill_registry")?;
    if reg.format != 1 || reg.skills.len() > MAX_SKILLS || reg.generation.is_empty() {
        return Err("corrupt_skill_registry".into());
    }
    for (id, e) in &reg.skills {
        verify_version(id, &e.current)?;
        if let Some(v) = &e.previous {
            verify_version(id, v)?;
        }
    }
    Ok(reg)
}
fn version_dir(r: &Path, id: &str, rev: &str) -> Result<PathBuf> {
    if !valid_id(id) || !hex(rev, 64) {
        return Err("invalid_skill_revision".into());
    }
    Ok(r.join("packages").join(id).join(rev))
}
fn manifest(d: &Path, rev: &str) -> Result<Manifest> {
    let m: Manifest = serde_json::from_slice(&bounded(&d.join(MANIFEST), 16 * 1024)?)
        .map_err(|_| "corrupt_skill_manifest")?;
    if m.len() > MAX_FILES
        || !m.contains_key("SKILL.md")
        || !m.iter().all(|(p, h)| {
            valid_path(p)
                && hex(&h.sha256, 64)
                && h.size
                    <= if p == "SKILL.md" {
                        MAX_SKILL_BYTES
                    } else {
                        MAX_RESOURCE_BYTES
                    }
        })
        || m.values()
            .try_fold(0usize, |sum, h| sum.checked_add(h.size))
            .is_none_or(|sum| sum > MAX_PACKAGE_BYTES)
        || fingerprint(&m) != rev
    {
        return Err("corrupt_skill_manifest".into());
    }
    Ok(m)
}
fn read_blob(d: &Path, p: &str, h: &Blob) -> Result<Vec<u8>> {
    if !valid_path(p) {
        return Err("invalid_skill_path".into());
    }
    let b = bounded(
        &d.join(p),
        if p == "SKILL.md" {
            MAX_SKILL_BYTES
        } else {
            MAX_RESOURCE_BYTES
        },
    )?;
    if b.len() != h.size || hash(&b) != h.sha256 {
        return Err("skill_content_changed".into());
    }
    Ok(b)
}
fn load_package(r: &Path, v: &Version) -> Result<Package> {
    let d = version_dir(r, &v.skill.name, &v.skill.revision)?;
    let m = manifest(&d, &v.skill.revision)?;
    let mut p = Package {
        source: v.source.clone(),
        warnings: v.warnings.clone(),
        ..Default::default()
    };
    for (path, h) in &m {
        p.files.insert(path.clone(), read_blob(&d, path, h)?);
    }
    if validate_package(&p)?.0.skill.name != v.skill.name {
        return Err("skill_content_changed".into());
    }
    Ok(p)
}
fn attach(r: &Path, v: &Version) -> Result<Skill> {
    let mut s = v.skill.clone();
    let d = version_dir(r, &s.name, &s.revision)?;
    // No disk reads for inactive bodies/resources. Digest is checked when hydrated.
    s.file = Some(d.join("SKILL.md"));
    Ok(s)
}
pub(super) fn catalog_entries(profile: &Path) -> Result<BTreeMap<String, Option<Skill>>> {
    let r = root(profile)?;
    registry(&r)?
        .skills
        .into_iter()
        .map(|(id, e)| {
            Ok((
                id,
                if e.enabled {
                    Some(attach(&r, &e.current)?)
                } else {
                    None
                },
            ))
        })
        .collect()
}

fn write_new(path: &Path, b: &[u8]) -> Result<()> {
    let p = path.parent().ok_or("invalid_skill_path")?;
    #[cfg(windows)]
    let _guards =
        crate::tools::local_path::pin_directory_tree(p).map_err(|_| "unsafe_skill_path")?;
    #[cfg(not(windows))]
    safe_existing(p)?;
    let mut f = File::create_new(path).map_err(|_| "skill_write_failed")?;
    f.write_all(b)
        .and_then(|_| f.sync_all())
        .map_err(|_| "skill_write_failed".into())
}
fn publish_package(r: &Path, p: &Package, v: &Version, m: &Manifest) -> Result<()> {
    dir(r)?;
    let objects = r.join("packages");
    dir(&objects)?;
    let parent = objects.join(&v.skill.name);
    dir(&parent)?;
    let dest = version_dir(r, &v.skill.name, &v.skill.revision)?;
    #[cfg(windows)]
    let _guards =
        crate::tools::local_path::pin_directory_tree(&parent).map_err(|_| "unsafe_skill_path")?;
    if dest.try_exists().map_err(|_| "skill_path_unreadable")? {
        load_package(r, v)?;
        return Ok(());
    }
    let stage = tempfile::Builder::new()
        .prefix(".staging-")
        .tempdir_in(&parent)
        .map_err(|_| "skill_stage_failed")?;
    for (name, b) in &p.files {
        let mut path = stage.path().to_path_buf();
        let mut parts = name.split('/').peekable();
        while let Some(part) = parts.next() {
            path.push(part);
            if parts.peek().is_some() {
                dir(&path)?;
            }
        }
        write_new(&path, b)?;
        read_blob(stage.path(), name, &m[name])?;
    }
    write_new(
        &stage.path().join(MANIFEST),
        &serde_json::to_vec(m).map_err(|_| "invalid_skill_manifest")?,
    )?;
    write_new(&stage.path().join("lease"), b"")?;
    fs::rename(stage.path(), &dest).map_err(|_| "skill_stage_failed")?;
    // The tempdir guard only knows the old (now nonexistent) staging path.
    load_package(r, v)?;
    Ok(())
}
fn save(r: &Path, reg: &Registry) -> Result<()> {
    let dest = r.join("registry.json");
    let bytes = serde_json::to_vec(reg).map_err(|_| "invalid_skill_registry")?;
    if bytes.len() > MAX_REGISTRY {
        return Err("skill_registry_limit".into());
    }
    dir(r)?;
    #[cfg(windows)]
    let _guards =
        crate::tools::local_path::pin_directory_tree(r).map_err(|_| "unsafe_skill_path")?;
    let mut tmp = tempfile::NamedTempFile::new_in(r).map_err(|_| "skill_write_failed")?;
    tmp.write_all(&bytes)
        .and_then(|_| tmp.as_file().sync_all())
        .map_err(|_| "skill_write_failed")?;
    tmp.persist(&dest)
        .map_err(|_| "skill_registry_write_failed")?;
    if registry(r)?.generation != reg.generation {
        return Err("uncertain_skill_commit".into());
    }
    Ok(())
}

pub(super) fn pin(path: &Path) -> Result<std::sync::Arc<File>> {
    let lease = path.parent().ok_or("invalid_skill_path")?.join("lease");
    safe_existing(&lease)?;
    let f = File::open(&lease).map_err(|_| "skill_unreadable")?;
    f.try_lock_shared().map_err(|_| "skill_in_use")?;
    Ok(std::sync::Arc::new(f))
}
/// Reap only our strict package/staging names below the same verified id.
/// An in-flight selected skill holds a shared lease until its turn finishes.
fn reap(r: &Path, id: &str, entry: Option<&Entry>) {
    let d = r.join("packages").join(id);
    if !valid_id(id) || safe_existing(&d).is_err() {
        return;
    }
    let Ok(items) = fs::read_dir(&d) else {
        return;
    };
    for item in items.flatten() {
        let name = item.file_name();
        let Some(rev) = name.to_str() else {
            continue;
        };
        let staging = rev
            .strip_prefix(".staging-")
            .is_some_and(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_alphanumeric()));
        if !hex(rev, 64) && !staging {
            continue;
        }
        if entry.is_some_and(|e| {
            e.current.skill.revision == rev
                || e.previous.as_ref().is_some_and(|v| v.skill.revision == rev)
        }) {
            continue;
        }
        let path = item.path();
        if path.parent() != Some(d.as_path()) || safe_existing(&path).is_err() {
            continue;
        }
        let _lock = if staging {
            None
        } else {
            let lease = path.join("lease");
            if safe_existing(&lease).is_err() {
                continue;
            }
            let Ok(f) = File::open(lease) else {
                continue;
            };
            if f.try_lock().is_err() {
                continue;
            }
            Some(f)
        };
        // remove_dir_all does not follow symlinks, including reparse points on Windows.
        let _ = fs::remove_dir_all(&path);
    }
}
fn meta(s: &Skill, e: Option<&Entry>) -> Value {
    let mut info = json!(s);
    info["enabled"] = json!(e.is_none_or(|e| e.enabled));
    info["managed"] = json!(e.is_some());
    info["can_rollback"] = json!(e.is_some_and(|e| e.previous.is_some()));
    info["origin"] = json!(e.map(|e| &e.current.source));
    info
}

struct Review {
    id: String,
    before: String,
    view: Value,
    next: Option<Version>,
}
fn review(
    profile: &Path,
    reg: &Registry,
    op: &str,
    id: Option<&str>,
    pkg: Option<&Package>,
) -> Result<Review> {
    if !matches!(
        op,
        "install" | "update" | "rollback" | "enable" | "disable" | "remove" | "inspect"
    ) {
        return Err("unknown_skill_operation".into());
    }
    if matches!(op, "install" | "update") != pkg.is_some() {
        return Err("invalid_skill_operation".into());
    }
    let candidate = pkg.map(validate_package).transpose()?;
    let name = id
        .or_else(|| candidate.as_ref().map(|(v, _)| v.skill.name.as_str()))
        .ok_or("missing_skill_name")?;
    if name.len() > 128 || !name.chars().all(super::name_char) {
        return Err("invalid_skill_name".into());
    }
    let key = name.to_lowercase();
    let e = reg.skills.get(&key);
    let r = root(profile)?;
    let (legacy, _) = super::legacy(profile)?;
    if e.is_none() && legacy.contains_key(&key) {
        if op != "inspect" {
            return Err("skill_name_reserved".into());
        }
        let skill = &legacy[&key];
        let content = if skill.source == "builtin" {
            BUILTIN
                .iter()
                .find(|(k, _)| *k == key)
                .map(|p| p.1.to_string())
        } else {
            skill.file.as_deref().and_then(super::open_skill)
        }
        .ok_or("skill_unreadable")?;
        return Ok(Review {
            id: key,
            before: String::new(),
            next: None,
            view: json!({"operation":"inspect","name":name,"skill":meta(skill,None),"content":content,"previousContent":null,"revision":skill.revision,"files":[{"path":"SKILL.md","size":content.len(),"sha256":hash(content.as_bytes()),"change":"unchanged"}],"warnings":[]}),
        });
    }
    if !valid_id(&key) || BUILTIN.iter().any(|(s, _)| *s == key) {
        return Err("skill_name_reserved".into());
    }
    if candidate.as_ref().is_some_and(|(v, _)| v.skill.name != key) {
        return Err("skill_name_mismatch".into());
    }
    if op == "install" {
        if e.is_some()
            || profile
                .parent()
                .ok_or("invalid_profile")?
                .join("skills")
                .join(&key)
                .try_exists()
                .map_err(|_| "skills_unreadable")?
        {
            return Err("skill_already_exists".into());
        }
        if reg.skills.len() >= MAX_SKILLS {
            return Err("skill_catalog_limit".into());
        }
    } else if e.is_none() {
        return Err("skill_not_found".into());
    }
    if (op == "enable" && e.is_some_and(|s| s.enabled))
        || (op == "disable" && e.is_some_and(|s| !s.enabled))
    {
        return Err("skill_state_unchanged".into());
    }
    let prior = e.map(|e| load_package(&r, &e.current)).transpose()?;
    let oldm = prior
        .as_ref()
        .map(validate_package)
        .transpose()?
        .map(|t| t.1)
        .unwrap_or_default();
    let rollback = if op == "rollback" {
        Some(
            e.and_then(|e| e.previous.as_ref())
                .ok_or("no_previous_skill_revision")?,
        )
    } else {
        None
    };
    let restore = rollback.map(|v| load_package(&r, v)).transpose()?;
    let next = candidate
        .map(|x| x.0)
        .or_else(|| rollback.cloned())
        .or_else(|| e.map(|e| e.current.clone()))
        .ok_or("missing_skill_file")?;
    let reviewed = pkg
        .or(restore.as_ref())
        .or(prior.as_ref())
        .ok_or("missing_skill_file")?;
    let (_, newm) = validate_package(reviewed)?;
    let content = |p: &Package| {
        p.files
            .get("SKILL.md")
            .and_then(|v| std::str::from_utf8(v).ok())
            .map(str::to_string)
    };
    let mut warnings = next.warnings.clone();
    if matches!(op, "update" | "rollback")
        && e.is_some_and(|e| {
            e.current.skill.allowed_tools != next.skill.allowed_tools
                || e.current.skill.unrestricted != next.skill.unrestricted
        })
    {
        warnings.push("skill_tool_policy_changed".into());
    }
    if op == "update"
        && e.is_some_and(|e| {
            e.current.source.kind != next.source.kind
                || e.current.source.repository != next.source.repository
                || e.current.source.path != next.source.path
        })
    {
        warnings.push("skill_source_changed".into());
    }
    if op == "update"
        && e.is_some_and(|e| {
            e.current.skill.revision == next.skill.revision && e.current.source == next.source
        })
    {
        return Err("skill_state_unchanged".into());
    }
    let files = oldm
        .keys()
        .chain(newm.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|path| {
            let old = oldm.get(path);
            let new = newm.get(path);
            let blob = new.or(old).unwrap();
            let change = if op == "remove" {
                "removed"
            } else {
                match (old, new) {
                    (Some(a), Some(b)) if a == b => "unchanged",
                    (None, Some(_)) => "added",
                    (Some(_), None) => "removed",
                    _ => "changed",
                }
            };
            json!({"path":path,"size":blob.size,"sha256":blob.sha256,"change":change})
        })
        .collect::<Vec<_>>();
    let view = json!({"operation":op,"name":key,"skill":meta(&next.skill,e),"source":next.source,
        "content":content(reviewed),"previousContent":prior.as_ref().and_then(content),"revision":next.skill.revision,
        "previousRevision":e.map(|e|&e.current.skill.revision),"previousSource":e.map(|e|&e.current.source),"files":files,"warnings":warnings});
    // Bind approval also to disabled state, prior rollback target, source pin, and intervening commits.
    let before = hash(
        &serde_json::to_vec(&(reg.generation.as_str(), e)).map_err(|_| "invalid_skill_registry")?,
    );
    Ok(Review {
        id: key,
        before,
        view,
        next: Some(next),
    })
}
impl Manager {
    pub(crate) fn list(&self, profile: &Path) -> Result<Value> {
        let r = root(profile)?;
        let reg = registry(&r)?;
        let (legacy, mut warnings) = super::legacy(profile)?;
        let mut out: BTreeMap<_, _> = legacy
            .iter()
            .map(|(k, s)| (k.clone(), meta(s, None)))
            .collect();
        for (k, e) in &reg.skills {
            if out.contains_key(k) {
                warnings.push(format!("legacy_name_conflict:{k}"));
            }
            out.insert(k.clone(), meta(&e.current.skill, Some(e)));
        }
        Ok(json!({"skills":out.into_values().collect::<Vec<_>>(),"warnings":warnings}))
    }
    pub(crate) fn inspect(&self, profile: &Path, id: &str) -> Result<Value> {
        let r = root(profile)?;
        let reg = registry(&r)?;
        let key = id.to_lowercase();
        let Some(e) = reg.skills.get(&key) else {
            return Ok(review(profile, &reg, "inspect", Some(id), None)?.view);
        };
        let v = &e.current;
        let d = version_dir(&r, &key, &v.skill.revision)?;
        let m = manifest(&d, &v.skill.revision)?;
        let content = String::from_utf8(read_blob(&d, "SKILL.md", &m["SKILL.md"])?)
            .map_err(|_| "invalid_skill_encoding")?;
        let files = m
            .iter()
            .map(|(p, h)| json!({"path":p,"size":h.size,"sha256":h.sha256,"change":"unchanged"}))
            .collect::<Vec<_>>();
        Ok(
            json!({"operation":"inspect","name":key,"skill":meta(&v.skill,Some(e)),"source":v.source,"content":content,"previousContent":null,
            "revision":v.skill.revision,"previousRevision":e.previous.as_ref().map(|p| &p.skill.revision),"files":files,"warnings":v.warnings}),
        )
    }
    pub(crate) fn preview(
        &self,
        profile: &Path,
        op: &str,
        id: Option<&str>,
        package: Option<Package>,
    ) -> Result<Value> {
        if op == "inspect" && package.is_none() {
            return self.inspect(profile, id.ok_or("missing_skill_name")?);
        }
        let r = root(profile)?;
        let review = review(profile, &registry(&r)?, op, id, package.as_ref())?;
        let token = uuid::Uuid::new_v4().simple().to_string();
        let mut pending = self.pending.lock().map_err(|_| "skill_manager_busy")?;
        pending.retain(|p| p.created.elapsed() < Duration::from_secs(900));
        while pending.len() >= 8 {
            pending.pop_front();
        }
        let mut view = review.view;
        view["previewToken"] = json!(token);
        view["preview_token"] = json!(token);
        pending.push_back(Pending {
            token,
            profile: profile.into(),
            operation: op.into(),
            id: review.id,
            before: review.before,
            package,
            created: Instant::now(),
        });
        Ok(view)
    }
    /// Cancel only the exact unopened preview in this profile. Commit consumes
    /// the same token under this lock, so the first decision wins.
    pub(crate) fn cancel(&self, profile: &Path, token: &str) -> Result<Value> {
        let mut previews = self.pending.lock().map_err(|_| "skill_manager_busy")?;
        let i = previews
            .iter()
            .position(|p| p.token == token && p.profile == profile);
        let cancelled = i.and_then(|i| previews.remove(i)).is_some();
        Ok(json!({"ok":true,"cancelled":cancelled}))
    }
    pub(crate) fn commit(&self, profile: &Path, token: &str) -> Result<Value> {
        let mut previews = self.pending.lock().map_err(|_| "skill_manager_busy")?;
        let i = previews
            .iter()
            .position(|p| p.token == token && p.profile == profile)
            .ok_or("stale_preview")?;
        let pending = previews.remove(i).ok_or("stale_preview")?;
        drop(previews);
        if pending.created.elapsed() > Duration::from_secs(900) {
            return Err("stale_preview".into());
        }
        let _guard = WRITER.lock().map_err(|_| "skill_manager_busy")?;
        let r = root(profile)?;
        let mut reg = registry(&r)?;
        let before = hash(
            &serde_json::to_vec(&(reg.generation.as_str(), reg.skills.get(&pending.id)))
                .map_err(|_| "invalid_skill_registry")?,
        );
        if before != pending.before {
            return Err("stale_preview".into());
        }
        let op = pending.operation.as_str();
        let p = review(
            profile,
            &reg,
            op,
            Some(&pending.id),
            pending.package.as_ref(),
        )
        .map_err(|e| {
            if matches!(
                e.as_str(),
                "skill_content_changed" | "skill_already_exists" | "skill_name_reserved"
            ) {
                "stale_preview".to_owned()
            } else {
                e
            }
        })?;
        if p.before != pending.before {
            return Err("stale_preview".into());
        }
        let next = p.next.ok_or("invalid_skill_operation")?;
        let rev = next.skill.revision.clone();
        if let Some(pkg) = &pending.package {
            let (_, m) = validate_package(pkg)?;
            publish_package(&r, pkg, &next, &m)?;
        }
        match op {
            "install" => {
                reg.skills.insert(
                    p.id.clone(),
                    Entry {
                        current: next,
                        previous: None,
                        enabled: true,
                    },
                );
            }
            "remove" => {
                reg.skills.remove(&p.id);
            }
            _ => {
                let e = reg.skills.get_mut(&p.id).ok_or("skill_not_found")?;
                match op {
                    "update" | "rollback" => {
                        e.previous = Some(std::mem::replace(&mut e.current, next));
                    }
                    "enable" => e.enabled = true,
                    "disable" => e.enabled = false,
                    _ => return Err("unknown_skill_operation".into()),
                }
            }
        }
        reg.generation = uuid::Uuid::new_v4().simple().to_string();
        save(&r, &reg)?;
        // Maintenance runs only after a confirmed mutation. Recover orphaned
        // stages from an interrupted install, even when the next skill id differs.
        let objects = r.join("packages");
        if safe_existing(&objects).is_ok() {
            if let Ok(entries) = fs::read_dir(&objects) {
                for id in entries
                    .flatten()
                    .take(MAX_SKILLS * 2)
                    .filter_map(|e| e.file_name().into_string().ok())
                {
                    if valid_id(&id) {
                        reap(&r, &id, reg.skills.get(&id));
                    }
                }
            }
        }
        Ok(json!({"ok":true,"operation":op,"name":p.id,"revision":rev}))
    }
}

#[cfg(test)]
fn read_resource(profile: &Path, id: &str, path: &str) -> Result<Value> {
    let r = root(profile)?;
    let reg = registry(&r)?;
    let v = &reg
        .skills
        .get(id)
        .filter(|e| e.enabled)
        .ok_or("skill_not_active")?
        .current;
    read_pinned_resource(profile, id, &v.skill.revision, path)
}
/// The caller binds id/revision to the selected, hydrated skill. Never interpret
/// resource contents as HTML, commands or installation instructions.
pub(crate) fn read_pinned_resource(
    profile: &Path,
    id: &str,
    rev: &str,
    path: &str,
) -> Result<Value> {
    if !valid_path(path) || !(path.starts_with("references/") || path.starts_with("assets/")) {
        return Err("invalid_skill_resource".into());
    }
    let d = version_dir(&root(profile)?, id, rev)?;
    let m = manifest(&d, rev)?;
    let h = m.get(path).ok_or("skill_resource_not_found")?;
    let b = read_blob(&d, path, h)?;
    let mut out = json!({"name":id,"revision":rev,"path":path,"size":b.len(),"sha256":h.sha256});
    if path.starts_with("references/") {
        out["content"] = json!(std::str::from_utf8(&b).map_err(|_| "invalid_skill_encoding")?);
        out["mediaType"] = json!("text/plain");
    } else {
        let media = match path
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            _ => return Err("invalid_skill_asset".into()),
        };
        out["mediaType"] = json!(media);
        // A text model gets only verified metadata; do not encode opaque pixels into context.
    }
    Ok(out)
}
pub(crate) fn copy_managed(source_data: &Path, target_data: &Path) -> Result<()> {
    let source = root(source_data)?;
    let reg = registry(&source)?;
    if reg.skills.is_empty() {
        return Ok(());
    }
    let target = root(target_data)?;
    if target.try_exists().map_err(|_| "skill_path_unreadable")? {
        return Err("skill_target_exists".into());
    }
    for e in reg.skills.values() {
        for v in std::iter::once(&e.current).chain(e.previous.iter()) {
            let p = load_package(&source, v)?;
            let (_, m) = validate_package(&p)?;
            publish_package(&target, &p, v, &m)?;
        }
    }
    save(&target, &reg)
}

#[cfg(test)]
#[path = "manager_tests.rs"]
mod tests;
