//! Public GitHub imports never clone a repository, execute its contents or write to disk.
//! The commit/tree pins, not mutable raw URLs or API-provided download URLs, own every byte.
use super::manager::{
    self, Package, Source, MAX_FILES, MAX_PACKAGE_BYTES, MAX_RESOURCE_BYTES, MAX_SKILL_BYTES,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};
use url::Url;

const TREE_BYTES: usize = 3 * 1024 * 1024;
const META_BYTES: usize = 256 * 1024;
const MAX_TREE_ENTRIES: usize = 12000;
const MAX_CANDIDATES: usize = 128;
const MAX_SOURCE_DEPTH: usize = 16;
const INVALID: &str = "Invalid public GitHub skill URL or path";
const BAD_DATA: &str = "Invalid response from GitHub";
const NOT_FOUND: &str = "No regular SKILL.md found at this location";
const LIMIT: &str = "GitHub listing exceeds the import limit; choose a specific skill subfolder";
type Res<T> = Result<T, String>;

#[derive(Debug, Clone, Serialize)]
pub struct GithubDiscovery {
    pub repository: String,
    pub revision: String,
    pub reference: String,
    pub paths: Vec<String>,
    pub recommended: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
enum Location {
    Repo,
    Tree,
    File,
}

#[derive(Debug)]
struct Input {
    repository: String,
    kind: Location,
    tail: Vec<String>,
    namespace: Option<String>,
}

fn safe_part(s: &str) -> bool {
    let stem = s
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !(s.is_empty()
        || s.len() > 160
        || s == "."
        || s == ".."
        || s.ends_with(['.', ' '])
        || s.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '%' | '#' | '@'
                )
        })
        || matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
        )
        || ["COM", "LPT"].iter().any(|p| {
            stem.strip_prefix(p)
                .is_some_and(|n| n.len() == 1 && matches!(n.as_bytes()[0], b'0'..=b'9'))
        }))
        && ![".git", ".hg", ".svn"]
            .iter()
            .any(|name| s.eq_ignore_ascii_case(name))
}
fn safe_dir(s: &str) -> bool {
    s.is_empty()
        || (s.len() <= 512
            && s.split('/').count() <= MAX_SOURCE_DEPTH
            && s.split('/').all(safe_part))
}
fn valid_repo(s: &str) -> bool {
    let Some((owner, repo)) = s.split_once('/') else {
        return false;
    };
    !owner.is_empty()
        && owner.len() <= 100
        && owner
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        && !repo.is_empty()
        && repo.len() <= 100
        && safe_part(repo)
        && repo
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
}
fn sha(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|c| c.is_ascii_hexdigit())
}
fn decode(s: &str) -> Res<String> {
    let mut out = Vec::with_capacity(s.len());
    let mut b = s.as_bytes().iter().copied();
    while let Some(c) = b.next() {
        if c == b'%' {
            let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
            let hi = b.next().and_then(digit).ok_or(INVALID)?;
            let lo = b.next().and_then(digit).ok_or(INVALID)?;
            out.push((hi << 4) | lo);
        } else {
            out.push(c)
        }
    }
    let out = String::from_utf8(out).map_err(|_| INVALID)?;
    safe_part(&out).then_some(out).ok_or_else(|| INVALID.into())
}
fn parse(input: &str) -> Res<Input> {
    // Parse before URL canonicalization so encoded or literal dot segments cannot disappear.
    let input = input.trim();
    if input.len() > 2048 || input.contains(['?', '#', '\\']) || input.chars().any(char::is_control)
    {
        return Err(INVALID.into());
    }
    let (host, path) = input
        .strip_prefix("https://")
        .and_then(|x| x.split_once('/'))
        .ok_or(INVALID)?;
    let raw = host.eq_ignore_ascii_case("raw.githubusercontent.com");
    if !raw && !host.eq_ignore_ascii_case("github.com") {
        return Err(INVALID.into());
    }
    let path = path.strip_suffix('/').unwrap_or(path);
    let mut parts = path
        .split('/')
        .map(decode)
        .collect::<Res<Vec<_>>>()?
        .into_iter();
    let owner = parts.next().ok_or(INVALID)?;
    let repo = parts.next().ok_or(INVALID)?;
    let repo = repo.strip_suffix(".git").unwrap_or(&repo);
    let repository = format!("{owner}/{repo}");
    if !valid_repo(&repository) {
        return Err(INVALID.into());
    }
    let kind = if raw {
        Location::File
    } else {
        match parts.next().as_deref() {
            None => Location::Repo,
            Some("tree") => Location::Tree,
            Some("blob" | "raw") => Location::File,
            _ => return Err(INVALID.into()),
        }
    };
    let mut tail = parts.collect::<Vec<_>>();
    let namespace = if tail.first().map(String::as_str) == Some("refs")
        && matches!(tail.get(1).map(String::as_str), Some("heads" | "tags"))
    {
        let ns = tail[1].clone();
        tail.drain(..2);
        Some(ns)
    } else {
        None
    };
    if kind == Location::File && tail.pop().as_deref() != Some("SKILL.md") {
        return Err(INVALID.into());
    }
    if (kind != Location::Repo && tail.is_empty()) || tail.len() > MAX_SOURCE_DEPTH + 1 {
        return Err(INVALID.into());
    }
    Ok(Input {
        repository,
        kind,
        tail,
        namespace,
    })
}

#[derive(Debug)]
enum Failure {
    Status(u16),
    Other(&'static str),
}
impl Failure {
    fn message(self) -> String {
        match self {
            Self::Status(403 | 429) => {
                "GitHub denied this request or its public rate limit was reached; retry later"
                    .into()
            }
            Self::Status(404) => "Public GitHub repository, revision or path was not found".into(),
            Self::Status(code) => format!("GitHub returned HTTP {code}"),
            Self::Other(x) => x.into(),
        }
    }
}
trait Transport {
    async fn get(&self, url: Url, cap: usize, blob: bool) -> Result<Vec<u8>, Failure>;
}
struct Public(reqwest::Client);
impl Transport for Public {
    async fn get(&self, url: Url, cap: usize, blob: bool) -> Result<Vec<u8>, Failure> {
        if url.scheme() != "https"
            || url.host_str() != Some("api.github.com")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
        {
            return Err(Failure::Other(INVALID));
        }
        let r = self
            .0
            .get(url)
            .header(
                reqwest::header::ACCEPT,
                if blob {
                    "application/vnd.github.raw+json"
                } else {
                    "application/vnd.github+json"
                },
            )
            .header(reqwest::header::ACCEPT_ENCODING, "identity")
            .timeout(Duration::from_secs(12))
            .send()
            .await
            .map_err(|_| Failure::Other("GitHub network request failed or timed out"))?;
        response_bytes(r, cap).await
    }
}
async fn response_bytes(mut r: reqwest::Response, cap: usize) -> Result<Vec<u8>, Failure> {
    let status = r.status();
    if status.is_redirection() {
        return Err(Failure::Other(
            "GitHub redirected the request; use the current public repository URL",
        ));
    }
    if !status.is_success() {
        return Err(Failure::Status(status.as_u16()));
    }
    if r.headers()
        .get(reqwest::header::CONTENT_ENCODING)
        .is_some_and(|v| !v.as_bytes().eq_ignore_ascii_case(b"identity"))
    {
        return Err(Failure::Other(BAD_DATA));
    }
    if r.content_length().is_some_and(|l| l > cap as u64) {
        return Err(Failure::Other("GitHub response exceeds the download limit"));
    }
    let mut body = Vec::new();
    while let Some(chunk) = r
        .chunk()
        .await
        .map_err(|_| Failure::Other("GitHub download interrupted"))?
    {
        if chunk.len() > cap.saturating_sub(body.len()) {
            return Err(Failure::Other("GitHub response exceeds the download limit"));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}
fn api(repo: &str, tail: &[&str]) -> Res<Url> {
    if !valid_repo(repo) {
        return Err(INVALID.into());
    }
    let mut u = Url::parse("https://api.github.com").map_err(|_| INVALID)?;
    u.path_segments_mut()
        .map_err(|_| INVALID)?
        .push("repos")
        .extend(repo.split('/'))
        .extend(tail.iter().copied());
    Ok(u)
}
async fn json<T: Transport, D: DeserializeOwned>(t: &T, u: Url, cap: usize) -> Res<D> {
    let bytes = t.get(u, cap, false).await.map_err(Failure::message)?;
    serde_json::from_slice(&bytes).map_err(|_| BAD_DATA.into())
}
#[derive(Deserialize)]
struct Repo {
    default_branch: String,
    private: bool,
}
#[derive(Deserialize)]
struct Object {
    #[serde(rename = "type")]
    kind: String,
    sha: String,
}
#[derive(Deserialize)]
struct Ref {
    #[serde(rename = "ref")]
    name: String,
    object: Object,
}
#[derive(Deserialize)]
struct Tag {
    object: Object,
}
#[derive(Deserialize)]
struct Commit {
    sha: String,
    tree: TreeId,
}
#[derive(Deserialize)]
struct TreeId {
    sha: String,
}
#[derive(Deserialize)]
struct Tree {
    sha: String,
    truncated: bool,
    tree: Vec<Entry>,
}
#[derive(Clone, Deserialize)]
struct Entry {
    path: String,
    mode: String,
    #[serde(rename = "type")]
    kind: String,
    sha: String,
    size: Option<usize>,
}
impl Entry {
    fn regular(&self) -> bool {
        self.kind == "blob" && self.mode == "100644" && sha(&self.sha)
    }
    fn directory(&self) -> bool {
        self.kind == "tree" && self.mode == "040000" && sha(&self.sha)
    }
}
fn valid_ref(reference: &str) -> bool {
    ["refs/heads/", "refs/tags/"].iter().any(|p| {
        reference
            .strip_prefix(p)
            .is_some_and(|s| !s.is_empty() && safe_dir(s))
    }) || sha(reference)
}
pub(super) fn valid_source(repository: &str, revision: &str, path: &str, reference: &str) -> bool {
    valid_repo(repository)
        && sha(revision)
        && safe_dir(path)
        && valid_ref(reference)
        && (!sha(reference) || revision.eq_ignore_ascii_case(reference))
}
async fn exact<T: Transport>(t: &T, repo: &str, r: &str) -> Res<String> {
    if !valid_ref(r) {
        return Err(INVALID.into());
    }
    if sha(r) {
        return Ok(r.to_ascii_lowercase());
    }
    let mut parts = vec!["git", "ref"];
    parts.extend(r.strip_prefix("refs/").ok_or(INVALID)?.split('/'));
    let found: Ref = json(t, api(repo, &parts)?, META_BYTES).await?;
    if found.name != r {
        return Err(BAD_DATA.into());
    }
    peel(t, repo, found.object).await
}
async fn peel<T: Transport>(t: &T, repo: &str, mut object: Object) -> Res<String> {
    for _ in 0..5 {
        if !sha(&object.sha) {
            return Err(BAD_DATA.into());
        }
        match object.kind.as_str() {
            "commit" => return Ok(object.sha.to_ascii_lowercase()),
            "tag" => {
                let tag: Tag =
                    json(t, api(repo, &["git", "tags", &object.sha])?, META_BYTES).await?;
                object = tag.object;
            }
            _ => return Err(BAD_DATA.into()),
        }
    }
    Err("Tag chain exceeds the import limit".into())
}
async fn choose_ref<T: Transport>(
    t: &T,
    input: &Input,
    default: &str,
) -> Res<(String, String, String)> {
    let repo = &input.repository;
    if input.kind == Location::Repo {
        let r = format!("refs/heads/{default}");
        return Ok((exact(t, repo, &r).await?, r, String::new()));
    }
    let first = input.tail.first().ok_or(INVALID)?;
    if input.namespace.is_none() && sha(first) {
        return Ok((
            first.to_ascii_lowercase(),
            first.to_ascii_lowercase(),
            input.tail[1..].join("/"),
        ));
    }
    // GitHub branch names may contain slashes. Match actual case-sensitive refs,
    // preferring the longest valid prefix and heads over tags in a tie.
    let combined = input.tail.join("/");
    let mut best: Option<(usize, Ref, String)> = None;
    for ns in ["heads", "tags"] {
        if input.namespace.as_ref().is_some_and(|v| v != ns) {
            continue;
        }
        let url = api(repo, &["git", "matching-refs", ns, first])?;
        let bytes = match t.get(url, META_BYTES, false).await {
            Ok(b) => b,
            Err(Failure::Status(404)) => continue,
            Err(e) => return Err(e.message()),
        };
        let found: Vec<Ref> = serde_json::from_slice(&bytes).map_err(|_| BAD_DATA)?;
        let prefix = format!("refs/{ns}/");
        for rr in found {
            let Some(name) = rr.name.strip_prefix(&prefix) else {
                continue;
            };
            if !valid_ref(&rr.name) {
                continue;
            }
            let rest = if combined == name {
                Some("")
            } else {
                combined
                    .strip_prefix(name)
                    .and_then(|x| x.strip_prefix('/'))
            };
            if let Some(dir) = rest {
                let n = name.len();
                if best.as_ref().is_none_or(|(prev, _, _)| n > *prev) {
                    best = Some((n, rr, dir.to_owned()));
                }
            }
        }
    }
    let (_, rr, dir) =
        best.ok_or("GitHub branch or tag was not found; use a full commit URL if needed")?;
    Ok((peel(t, repo, rr.object).await?, rr.name, dir))
}

async fn tree<T: Transport>(t: &T, repo: &str, id: &str, recursive: bool) -> Res<Vec<Entry>> {
    if !sha(id) {
        return Err(INVALID.into());
    }
    let mut u = api(repo, &["git", "trees", id])?;
    if recursive {
        u.query_pairs_mut().append_pair("recursive", "1");
    }
    let result: Tree = json(t, u, TREE_BYTES).await?;
    if result.truncated || result.tree.len() > MAX_TREE_ENTRIES {
        return Err(LIMIT.into());
    }
    if (!recursive && result.tree.iter().any(|e| e.path.contains('/')))
        || !result.sha.eq_ignore_ascii_case(id)
    {
        return Err(BAD_DATA.into());
    }
    Ok(result.tree)
}
async fn root<T: Transport>(t: &T, repo: &str, revision: &str) -> Res<String> {
    if !sha(revision) {
        return Err(INVALID.into());
    }
    let c: Commit = json(t, api(repo, &["git", "commits", revision])?, META_BYTES).await?;
    if !c.sha.eq_ignore_ascii_case(revision) || !sha(&c.tree.sha) {
        return Err(BAD_DATA.into());
    }
    Ok(c.tree.sha)
}
fn license(path: &str) -> bool {
    let path = path.to_ascii_uppercase();
    let stem = path
        .strip_suffix(".MD")
        .or_else(|| path.strip_suffix(".TXT"))
        .unwrap_or(&path);
    matches!(stem, "LICENSE" | "COPYING" | "NOTICE")
}
async fn scoped<T: Transport>(
    t: &T,
    repo: &str,
    revision: &str,
    dir: &str,
    recursive: bool,
) -> Res<(Vec<Entry>, Vec<Entry>)> {
    if !safe_dir(dir) {
        return Err(INVALID.into());
    }
    let mut id = root(t, repo, revision).await?;
    let mut licenses = Vec::new();
    if !dir.is_empty() {
        for (i, p) in dir.split('/').enumerate() {
            let children = tree(t, repo, &id, false).await?;
            let entry = children
                .iter()
                .find(|e| e.path == p && e.directory())
                .ok_or(NOT_FOUND)?;
            id = entry.sha.clone();
            if i == 0 {
                licenses.extend(
                    children
                        .into_iter()
                        .filter(|e| license(&e.path) && e.regular()),
                );
            }
        }
    }
    Ok((tree(t, repo, &id, recursive).await?, licenses))
}
fn candidates(entries: &[Entry], dir: &str, exact_only: bool, repo: &str) -> Res<Vec<String>> {
    let mut paths = BTreeSet::new();
    for e in entries.iter().filter(|e| e.regular()) {
        let sub = if e.path == "SKILL.md" {
            ""
        } else if !exact_only {
            let Some(s) = e.path.strip_suffix("/SKILL.md") else {
                continue;
            };
            s
        } else {
            continue;
        };
        let full = if dir.is_empty() {
            sub.to_owned()
        } else if sub.is_empty() {
            dir.to_owned()
        } else {
            format!("{dir}/{sub}")
        };
        if !safe_dir(&full) {
            continue;
        }
        paths.insert(full);
        if paths.len() > MAX_CANDIDATES {
            return Err(LIMIT.into());
        }
    }
    if paths.is_empty() {
        return Err(NOT_FOUND.into());
    }
    let canonical = format!("skills/{}", repo.rsplit('/').next().unwrap_or_default());
    let mut paths: Vec<_> = paths.into_iter().collect();
    paths.sort_by_key(|s| {
        if s.is_empty() || s == &canonical {
            0
        } else if s.starts_with("skills/") {
            1
        } else {
            2
        }
    }); // Stable within groups.
    Ok(paths)
}
async fn discover_with<T: Transport>(t: &T, url: &str) -> Res<GithubDiscovery> {
    let input = parse(url)?;
    let metadata: Repo = json(t, api(&input.repository, &[])?, META_BYTES).await?;
    if metadata.private {
        return Err("Only public repositories can be imported".into());
    }
    let (revision, reference, dir) = choose_ref(t, &input, &metadata.default_branch).await?;
    let exact_only = input.kind == Location::File;
    let (entries, _) = scoped(t, &input.repository, &revision, &dir, !exact_only).await?;
    let paths = candidates(&entries, &dir, exact_only, &input.repository)?;
    let canonical = format!(
        "skills/{}",
        input.repository.rsplit('/').next().unwrap_or_default()
    );
    let recommended = if paths.len() == 1 {
        Some(paths[0].clone())
    } else {
        let mut preferred = paths.iter().filter(|p| {
            **p == dir
                || (input.kind == Location::Repo && p.as_str().eq_ignore_ascii_case(&canonical))
        });
        let first = preferred.next().cloned();
        if preferred.next().is_none() {
            first
        } else {
            None
        }
    };
    Ok(GithubDiscovery {
        repository: input.repository,
        revision,
        reference,
        paths,
        recommended,
    })
}
async fn refresh_with<T: Transport>(
    t: &T,
    repo: &str,
    reference: &str,
    path: &str,
) -> Res<GithubDiscovery> {
    if !valid_repo(repo) || !valid_ref(reference) || !safe_dir(path) {
        return Err(INVALID.into());
    }
    let revision = exact(t, repo, reference).await?;
    let (entries, _) = scoped(t, repo, &revision, path, false).await?;
    let paths = candidates(&entries, path, true, repo)?;
    Ok(GithubDiscovery {
        repository: repo.into(),
        revision,
        reference: reference.into(),
        paths,
        recommended: Some(path.into()),
    })
}
fn plan(entries: Vec<Entry>, licenses: Vec<Entry>) -> Res<(BTreeMap<String, Entry>, Vec<String>)> {
    let mut files = BTreeMap::new();
    let mut folded = BTreeSet::new();
    let mut warnings = BTreeSet::new();
    let mut total = 0usize;
    let mut add = |e: Entry| -> Res<()> {
        if !e.regular() {
            return Err("Non-regular skill file (symlink, executable or submodule) refused".into());
        }
        if !manager::valid_path(&e.path) {
            return Err("Invalid skill resource path or type".into());
        }
        let size = e.size.ok_or(BAD_DATA)?;
        let cap = if e.path == "SKILL.md" {
            MAX_SKILL_BYTES
        } else {
            MAX_RESOURCE_BYTES
        };
        if size > cap || size > MAX_PACKAGE_BYTES.saturating_sub(total) || files.len() >= MAX_FILES
        {
            return Err("Skill package exceeds size or file-count limits".into());
        }
        if !folded.insert(e.path.to_lowercase()) {
            return Err("Duplicate case-insensitive package path".into());
        }
        total += size;
        files.insert(e.path.clone(), e);
        Ok(())
    };
    let local_licenses = entries
        .iter()
        .filter(|e| license(&e.path))
        .map(|e| e.path.to_lowercase())
        .collect::<BTreeSet<_>>();
    for e in entries {
        let path = e.path.as_str();
        let first = path.split('/').next().unwrap_or_default();
        if first.eq_ignore_ascii_case("scripts") {
            warnings.insert("scripts_ignored".to_owned());
            continue;
        }
        let resource = matches!(first, "references" | "assets");
        if !resource && path != "SKILL.md" && !license(path) {
            if first.eq_ignore_ascii_case("references")
                || first.eq_ignore_ascii_case("assets")
                || path.eq_ignore_ascii_case("SKILL.md")
            {
                return Err("Case-ambiguous package path".into());
            }
            if e.kind != "tree" {
                warnings.insert("unsupported_files_ignored".to_owned());
            }
            continue;
        }
        if resource {
            if !safe_dir(path) {
                return Err("Unsafe skill resource path".into());
            }
            if e.directory() {
                continue;
            }
            if e.kind != "blob" || matches!(e.mode.as_str(), "120000" | "160000") {
                return Err("Linked skill resource refused".into());
            }
            if !manager::valid_path(path) {
                warnings.insert("unsupported_files_ignored".to_owned());
                continue;
            }
        }
        add(e)?;
    }
    for e in licenses {
        if !local_licenses.contains(&e.path.to_lowercase()) {
            add(e)?;
        }
    }
    if !files.contains_key("SKILL.md") {
        return Err(NOT_FOUND.into());
    }
    Ok((files, warnings.into_iter().collect()))
}
fn verify_blob(blob: &[u8], entry: &Entry) -> Res<()> {
    if entry.size != Some(blob.len()) {
        return Err("GitHub blob size differs from the pinned tree".into());
    }
    // Git object identity, NOT a signature or evidence of publisher trust.
    let mut hash = Sha1::new();
    hash.update(format!("blob {}\0", blob.len()).as_bytes());
    hash.update(blob);
    if !format!("{:x}", hash.finalize()).eq_ignore_ascii_case(&entry.sha) {
        return Err("GitHub blob does not match the pinned tree".into());
    }
    Ok(())
}
async fn fetch_with<T: Transport>(
    t: &T,
    repository: &str,
    revision: &str,
    path: &str,
    reference: &str,
) -> Res<Package> {
    if !valid_source(repository, revision, path, reference) {
        return Err(INVALID.into());
    }
    // Never descend into scripts, unrelated source folders or another skill to package a directory.
    let (mut entries, licenses) = scoped(t, repository, revision, path, false).await?;
    if !entries.iter().any(|e| e.path == "SKILL.md" && e.regular()) {
        return Err(NOT_FOUND.into());
    }
    for folder in ["references", "assets"] {
        if let Some(dir) = entries.iter().find(|e| e.path == folder && e.directory()) {
            let children = tree(t, repository, &dir.sha, true).await?;
            if children.len() > MAX_TREE_ENTRIES.saturating_sub(entries.len()) {
                return Err(LIMIT.into());
            }
            entries.extend(children.into_iter().map(|mut file| {
                file.path = format!("{folder}/{}", file.path);
                file
            }));
        }
    }
    let (selected, warnings) = plan(entries, licenses)?;
    let mut files = BTreeMap::new();
    for (name, entry) in selected {
        let bytes = t
            .get(
                api(repository, &["git", "blobs", &entry.sha])?,
                entry.size.ok_or(BAD_DATA)?,
                true,
            )
            .await
            .map_err(Failure::message)?;
        verify_blob(&bytes, &entry)?;
        files.insert(name, bytes);
    }
    Ok(Package {
        files,
        source: Source {
            kind: "github".into(),
            repository: repository.into(),
            revision: revision.to_ascii_lowercase(),
            path: path.into(),
            reference: reference.into(),
        },
        warnings,
    })
}
fn public() -> Res<Public> {
    Ok(Public(crate::tools::web::skill_import_client()?))
}
pub async fn discover(url: &str) -> Res<GithubDiscovery> {
    tokio::time::timeout(Duration::from_secs(60), discover_with(&public()?, url))
        .await
        .map_err(|_| "GitHub discovery timed out")?
}
pub async fn refresh(repository: &str, reference: &str, path: &str) -> Res<GithubDiscovery> {
    tokio::time::timeout(
        Duration::from_secs(60),
        refresh_with(&public()?, repository, reference, path),
    )
    .await
    .map_err(|_| "GitHub update check timed out")?
}
pub async fn fetch(repository: &str, revision: &str, path: &str, reference: &str) -> Res<Package> {
    tokio::time::timeout(
        Duration::from_secs(90),
        fetch_with(&public()?, repository, revision, path, reference),
    )
    .await
    .map_err(|_| "GitHub download timed out")?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{collections::VecDeque, sync::Mutex};
    const R: &str = "Owner/MixedCase";
    const PIN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const T1: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const T2: &str = "cccccccccccccccccccccccccccccccccccccccc";
    fn rt<F: std::future::Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(f)
    }
    fn blob(bytes: &[u8]) -> String {
        let mut h = Sha1::new();
        h.update(format!("blob {}\0", bytes.len()));
        h.update(bytes);
        format!("{:x}", h.finalize())
    }
    fn entry(p: &str, bytes: &[u8]) -> serde_json::Value {
        json!({"path":p,"mode":"100644","type":"blob","size":bytes.len(),"sha":blob(bytes)})
    }
    fn tree_obj(id: &str, children: Vec<serde_json::Value>) -> Vec<u8> {
        serde_json::to_vec(&json!({"sha":id,"truncated":false,"tree":children})).unwrap()
    }
    fn bytes(v: serde_json::Value) -> Vec<u8> {
        serde_json::to_vec(&v).unwrap()
    }
    type Step = (String, bool, Result<Vec<u8>, Failure>);
    struct Fixture(Mutex<VecDeque<Step>>);
    impl Fixture {
        fn new(steps: Vec<Step>) -> Self {
            Self(Mutex::new(steps.into()))
        }
        fn done(&self) {
            assert!(self.0.lock().unwrap().is_empty())
        }
    }
    impl Transport for Fixture {
        async fn get(&self, url: Url, cap: usize, raw: bool) -> Result<Vec<u8>, Failure> {
            let (path, expected, body) = self
                .0
                .lock()
                .unwrap()
                .pop_front()
                .expect("unexpected HTTP call");
            assert_eq!(
                url.as_str(),
                format!("https://api.github.com/repos/{R}{path}")
            );
            assert_eq!(raw, expected);
            let body = body?;
            if body.len() > cap {
                return Err(Failure::Other("response over cap"));
            }
            Ok(body)
        }
    }
    fn step(p: &str, b: Vec<u8>) -> Step {
        (p.to_owned(), false, Ok(b))
    }
    fn gitref(name: &str, id: &str) -> serde_json::Value {
        json!({"ref":name,"object":{"type":"commit","sha":id}})
    }
    fn commit() -> Step {
        step(
            &format!("/git/commits/{PIN}"),
            bytes(json!({"sha":PIN,"tree":{"sha":T1}})),
        )
    }
    #[test]
    fn parse_public_urls_and_refuse_secrets_ambiguity_or_encoded_traversal() {
        for u in [
            "http://github.com/x/y",
            "https://u@github.com/x/y",
            "https://github.com:443/x/y",
            "https://evil.tld/x/y",
            "https://github.com/x/y?token=hidden",
            "https://raw.githubusercontent.com/x/y/main/README.md",
            "https://github.com/x/y/blob/main/a%2Fz/SKILL.md",
            "https://github.com/x/y/tree/main/%2e%2e/x",
            "https://github.com/x/y/tree/main/%255cfoo",
            "https://github.com/x/y/blob/main/%43ON/SKILL.md",
            "https://github.com/x/y/tree/main/a%3ab",
            "https://github.com/x/y/tree/main/..%5cx",
            "https://github.com/x/y/issues",
            "https://github.com/x/y/tree/main/#anchor",
        ] {
            assert_eq!(parse(u).unwrap_err(), INVALID, "{u}");
        }
        let x=parse("https://raw.githubusercontent.com/Owner/MixedCase/refs/heads/Feature/X/My%20Skill/SKILL.md").unwrap();
        assert_eq!(x.repository, R);
        assert_eq!(x.namespace.as_deref(), Some("heads"));
        assert_eq!(x.tail, ["Feature", "X", "My Skill"]);
        assert_eq!(x.kind, Location::File);
    }
    #[test]
    fn repo_discovery_pins_and_sorts_real_roots_without_reading_any_blob() {
        let f = Fixture::new(vec![
            step("", bytes(json!({"private":false,"default_branch":"Main"}))),
            step("/git/ref/heads/Main", bytes(gitref("refs/heads/Main", PIN))),
            commit(),
            step(
                &format!("/git/trees/{T1}?recursive=1"),
                tree_obj(
                    T1,
                    vec![
                        entry(".openclaw/skills/MixedCase/SKILL.md", b"1"),
                        entry("skills/MixedCase/SKILL.md", b"2"),
                        json!({"path":"unsafe/SKILL.md","mode":"120000","type":"blob","sha":T2,"size":4}),
                    ],
                ),
            ),
        ]);
        let result = rt(discover_with(&f, &format!("https://github.com/{R}"))).unwrap();
        assert_eq!(result.recommended.as_deref(), Some("skills/MixedCase"));
        assert_eq!(result.revision, PIN);
        assert_eq!(result.reference, "refs/heads/Main");
        assert_eq!(
            result.paths,
            ["skills/MixedCase", ".openclaw/skills/MixedCase"]
        );
        f.done();
    }
    #[test]
    fn slash_ref_longest_prefix_case_sensitive_and_explicit_subtree() {
        let f = Fixture::new(vec![
            step("", bytes(json!({"private":false,"default_branch":"Main"}))),
            step(
                "/git/matching-refs/heads/Feature",
                bytes(json!([
                    gitref("refs/heads/Feature", T2),
                    gitref("refs/heads/Feature/ABC", PIN),
                    gitref("refs/heads/feature/ABC", T2)
                ])),
            ),
            step(
                "/git/matching-refs/tags/Feature",
                bytes(json!([gitref("refs/tags/Feature/ABC", T2)])),
            ),
            commit(),
            step(
                &format!("/git/trees/{T1}"),
                tree_obj(
                    T1,
                    vec![json!({"path":"Docs","mode":"040000","type":"tree","sha":T2})],
                ),
            ),
            step(
                &format!("/git/trees/{T2}"),
                tree_obj(T2, vec![entry("SKILL.md", b"# test")]),
            ),
        ]);
        let d = rt(discover_with(
            &f,
            &format!("https://github.com/{R}/blob/Feature/ABC/Docs/SKILL.md"),
        ))
        .unwrap();
        assert_eq!(d.reference, "refs/heads/Feature/ABC");
        assert_eq!(d.paths, ["Docs"]);
        assert_eq!(d.revision, PIN);
        f.done();
    }
    #[test]
    fn fetch_only_pinned_allowed_bytes_including_license_no_scripts() {
        const T3: &str = "dddddddddddddddddddddddddddddddddddddddd";
        let md = b"---\r\nname: test\r\n---\r\nKeep native bytes.\r\n";
        let lic = b"License\r\n";
        let reference = b"Facts\n";
        let mut steps = vec![
            commit(),
            step(
                &format!("/git/trees/{T1}"),
                tree_obj(
                    T1,
                    vec![
                        entry("LICENSE", lic),
                        json!({"path":"Demo","mode":"040000","type":"tree","sha":T2}),
                    ],
                ),
            ),
            step(
                &format!("/git/trees/{T2}"),
                tree_obj(
                    T2,
                    vec![
                        entry("SKILL.md", md),
                        json!({"path":"references","mode":"040000","type":"tree","sha":T3}),
                        json!({"path":"scripts","mode":"040000","type":"tree","sha":T1}),
                    ],
                ),
            ),
            step(
                &format!("/git/trees/{T3}?recursive=1"),
                tree_obj(T3, vec![entry("thing.md", reference)]),
            ),
        ];
        for b in [&lic[..], &md[..], &reference[..]] {
            steps.push((format!("/git/blobs/{}", blob(b)), true, Ok(b.to_vec())));
        }
        let f = Fixture::new(steps);
        let p = rt(fetch_with(&f, R, PIN, "Demo", "refs/heads/Main")).unwrap();
        assert_eq!(p.files.len(), 3);
        assert_eq!(p.files["SKILL.md"], md);
        assert_eq!(p.files["LICENSE"], lic);
        assert_eq!(p.warnings, ["scripts_ignored"]);
        assert_eq!(p.source.reference, "refs/heads/Main");
        f.done();
    }
    #[test]
    fn manual_refresh_exact_same_skill_and_annotated_tag() {
        let f = Fixture::new(vec![
            step(
                "/git/ref/tags/V1",
                bytes(json!({"ref":"refs/tags/V1","object":{"type":"tag","sha":T2}})),
            ),
            step(
                &format!("/git/tags/{T2}"),
                bytes(json!({"object":{"type":"commit","sha":PIN}})),
            ),
            commit(),
            step(
                &format!("/git/trees/{T1}"),
                tree_obj(T1, vec![entry("SKILL.md", b"x")]),
            ),
        ]);
        let d = rt(refresh_with(&f, R, "refs/tags/V1", "")).unwrap();
        assert_eq!(d.paths, [""]);
        assert_eq!(d.revision, PIN);
        f.done();
    }
    #[test]
    fn tampered_blob_does_not_make_a_package() {
        let md = entry("SKILL.md", b"one");
        let f = Fixture::new(vec![
            commit(),
            step(&format!("/git/trees/{T1}"), tree_obj(T1, vec![md])),
            (
                format!("/git/blobs/{}", blob(b"one")),
                true,
                Ok(b"two".to_vec()),
            ),
        ]);
        assert!(rt(fetch_with(&f, R, PIN, "", "refs/heads/Main"))
            .err()
            .unwrap()
            .contains("does not match"));
        f.done();
    }
    #[test]
    fn linked_duplicate_traversal_or_oversize_resources_fail_before_blob_download() {
        for vals in [
            vec![json!({"path":"assets/p.png","mode":"120000","type":"blob","sha":T1,"size":4})],
            vec![json!({"path":"references","mode":"160000","type":"commit","sha":T1})],
            vec![entry("references/../out.md", b"x")],
            vec![
                entry("references/file.md", b"x"),
                entry("references/File.md", b"y"),
            ],
            vec![
                json!({"path":"references/huge.txt","mode":"100644","type":"blob","sha":T1,"size":MAX_RESOURCE_BYTES+1}),
            ],
            vec![entry("sKiLL.md", b"y")],
        ] {
            let mut rows = vec![entry("SKILL.md", b"ok")];
            rows.extend(vals);
            assert!(plan(serde_json::from_value(json!(rows)).unwrap(), vec![]).is_err());
        }
    }
    #[test]
    fn limited_or_truncated_never_falls_back_to_other_hosts_or_git() {
        for status in [301, 403, 429, 500] {
            let f = Fixture::new(vec![(String::new(), false, Err(Failure::Status(status)))]);
            assert!(rt(discover_with(&f, &format!("https://github.com/{R}"))).is_err());
            f.done();
        }
        let f = Fixture::new(vec![
            commit(),
            step(
                &format!("/git/trees/{T1}"),
                bytes(json!({"sha":T1,"truncated":true,"tree":[entry("SKILL.md",b"x")]})),
            ),
        ]);
        assert!(rt(fetch_with(&f, R, PIN, "", "refs/heads/Main")).is_err());
        f.done();
    }
    #[test]
    fn controlled_http_rejects_redirects_status_and_body_overruns() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let responses = [
            "302 Found\r\nLocation: http://127.0.0.1:1/never\r\nContent-Length: 0\r\n\r\n",
            "429 Too Many Requests\r\nContent-Length: 0\r\n\r\n",
            "200 OK\r\nContent-Length: 8\r\n\r\n12345678",
            "200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n",
            "200 OK\r\nContent-Length: 4\r\n\r\n1234",
        ];
        let server = std::thread::spawn(move || {
            for response in responses {
                let (mut socket, _) = listener.accept().unwrap();
                let mut buf = [0u8; 1024];
                let _ = socket.read(&mut buf);
                let _ = write!(socket, "HTTP/1.1 {response}");
            }
        });
        rt(async {
            // Same no-redirect client as production, loopback only for this reader test.
            let client = crate::tools::web::skill_import_client().unwrap();
            for i in 0..responses.len() {
                let r = client
                    .get(&origin)
                    .header(reqwest::header::CONNECTION, "close")
                    .timeout(Duration::from_secs(3))
                    .send()
                    .await
                    .unwrap();
                let answer = response_bytes(r, 4).await;
                match i {
                    0 => {
                        assert!(matches!(answer,Err(Failure::Other(s)) if s.contains("redirected")))
                    }
                    1 => assert!(matches!(answer, Err(Failure::Status(429)))),
                    2 | 3 => {
                        assert!(matches!(answer,Err(Failure::Other(s)) if s.contains("limit")))
                    }
                    _ => assert_eq!(answer.unwrap(), b"1234"),
                }
            }
        });
        server.join().unwrap();
    }
    #[test]
    #[ignore = "explicit public network / GitHub rate limit; no installation or profile access"]
    fn live_public_ponytail() {
        rt(async {
            let discovery = discover("https://github.com/DietrichGebert/ponytail")
                .await
                .unwrap();
            let canonical = "skills/ponytail";
            assert!(discovery.paths.iter().any(|p| p == canonical));
            let p = fetch(
                &discovery.repository,
                &discovery.revision,
                canonical,
                &discovery.reference,
            )
            .await
            .unwrap();
            assert!(p.files.contains_key("SKILL.md"));
            assert!(p.files.keys().any(|f| license(f)));
            assert_eq!(p.source.revision, discovery.revision);
            eprintln!(
                "Verified {} at {}: {} candidates; {} package files; {} bytes (not installed)",
                p.source.repository,
                p.source.revision,
                discovery.paths.len(),
                p.files.len(),
                p.files.values().map(Vec::len).sum::<usize>()
            );
        });
    }
}
