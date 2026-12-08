use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use tokio_util::sync::CancellationToken;

use super::model::{
    CACHE_FILE, ExpectedBefore, IntentEntry, JOURNAL_FILE, MANIFEST_FILE, MAX_BATCH_BYTES,
    MAX_BATCH_PAGES, MAX_MANIFEST_BYTES, Manifest, PageKind, PagePlan, PublishIntent, SERVICE_DIR,
    cache_from_manifest,
};
use super::names::{PageMapping, validate_relative_path};
use super::render::RenderSnapshot;
use super::{
    ExportError, ExportMode, ExportOptions, ExportStats, check_cancelled, conflict, hash_bytes,
    io_error,
};

pub(super) struct VaultSession {
    pub vault: PathBuf,
    pub manifest: Manifest,
    manifest_hash: Option<String>,
    _lock: VaultLock,
    #[cfg(test)]
    pub fail_at: Option<Checkpoint>,
    #[cfg(test)]
    pub exit_on_fault: bool,
}

struct VaultLock(File);

impl Drop for VaultLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Checkpoint {
    BeforeIntent,
    AfterIntent,
    AfterPage(usize),
    AfterManifest,
    AfterCache,
    DuringCleanup,
}

pub(super) struct PreparedPage {
    pub plan: PagePlan,
    pub bytes: Option<Vec<u8>>,
}

struct ManifestPublication {
    manifest: Manifest,
    bytes: Vec<u8>,
}

impl VaultSession {
    pub(super) fn open(vault: PathBuf) -> Result<Self, ExportError> {
        fs::create_dir_all(&vault).map_err(|source| io_error(&vault, source))?;
        ensure_directory(&vault.join(SERVICE_DIR))?;
        ensure_directory(&vault.join(SERVICE_DIR).join("staging"))?;
        ensure_directory(&vault.join("pous"))?;
        ensure_directory(&vault.join("types"))?;
        let lock_path = vault.join(SERVICE_DIR).join("vault.lock");
        check_regular_or_absent(&lock_path)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|source| io_error(&lock_path, source))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Err(ExportError::Busy(vault)),
            Err(std::fs::TryLockError::Error(source)) => return Err(io_error(&lock_path, source)),
        }
        let lock = VaultLock(lock);
        let (manifest, manifest_hash) = read_manifest(&vault)?;
        if manifest.revision == 0
            && vault.join(CACHE_FILE).exists()
            && !vault.join(SERVICE_DIR).join(JOURNAL_FILE).exists()
        {
            let mut paths = vec![CACHE_FILE.to_owned()];
            for directory in ["pous", "types"] {
                for entry in fs::read_dir(vault.join(directory))
                    .map_err(|source| io_error(vault.join(directory), source))?
                {
                    let entry = entry.map_err(|source| io_error(vault.join(directory), source))?;
                    if entry
                        .path()
                        .extension()
                        .is_some_and(|extension| extension == "md")
                    {
                        paths.push(format!(
                            "{directory}/{}",
                            entry.file_name().to_string_lossy()
                        ));
                    }
                }
            }
            paths.sort();
            return Err(conflict(
                "Legacy vault has no ownership manifest; explicit ownership migration is required",
                paths,
            ));
        }
        Ok(Self {
            vault,
            manifest,
            manifest_hash,
            _lock: lock,
            #[cfg(test)]
            fail_at: None,
            #[cfg(test)]
            exit_on_fault: false,
        })
    }

    pub(super) fn current_hash(&self, relative_path: &str) -> Result<Option<String>, ExportError> {
        file_hash(&self.checked_target(relative_path)?)
    }

    fn checked_target(&self, relative_path: &str) -> Result<PathBuf, ExportError> {
        let kind = if relative_path == "_index.md" {
            PageKind::Index
        } else if relative_path.starts_with("pous/") {
            PageKind::Pou
        } else {
            PageKind::Type
        };
        validate_relative_path(relative_path, kind)?;
        let target = self.vault.join(relative_path);
        if let Some(parent) = target.parent() {
            check_directory(parent)?;
        }
        Ok(target)
    }

    pub(super) fn recover(&mut self, token: &CancellationToken) -> Result<(), ExportError> {
        check_cancelled(token)?;
        let path = self.vault.join(SERVICE_DIR).join(JOURNAL_FILE);
        let Some(bytes) = read_optional(&path, MAX_BATCH_BYTES)? else {
            return Ok(());
        };
        let intent: PublishIntent = serde_json::from_slice(&bytes).map_err(|_| {
            conflict(
                "Invalid export recovery journal",
                vec![path.display().to_string()],
            )
        })?;
        let publication = self.validate_intent(&intent)?;
        if self.manifest.revision == intent.next_manifest_revision {
            if intent
                .updates
                .iter()
                .any(|(key, page)| self.manifest.pages.get(key) != Some(page))
            {
                return Err(conflict(
                    "Committed manifest disagrees with recovery journal",
                    vec![MANIFEST_FILE.to_owned()],
                ));
            }
            self.write_cache()?;
            self.cleanup(&intent)?;
            return Ok(());
        }
        if self.manifest.revision != intent.base_manifest_revision {
            return Err(conflict(
                "Manifest revision does not match recovery journal",
                vec![MANIFEST_FILE.to_owned()],
            ));
        }
        self.finish_intent(&intent, publication, true, token)
    }

    pub(super) fn publish(
        &mut self,
        plans: Vec<PagePlan>,
        rendering: &RenderSnapshot,
        mapping: &PageMapping,
        options: &ExportOptions,
        token: &CancellationToken,
    ) -> Result<ExportStats, ExportError> {
        let mut stats = ExportStats {
            vault_path: self.vault.display().to_string(),
            mode: options.mode,
            ..ExportStats::default()
        };
        stats.files_skipped = plans
            .iter()
            .filter(|plan| plan.page.kind != PageKind::Index && !plan.write)
            .count();
        let active_keys: BTreeSet<_> = plans.iter().map(|plan| plan.key.clone()).collect();
        let mut stale = Vec::new();
        for (key, page) in &self.manifest.pages {
            if page.active && !active_keys.contains(key) {
                let mut page = page.clone();
                page.active = false;
                stale.push(PagePlan {
                    key: key.clone(),
                    page,
                    expected_before: ExpectedBefore::Absent,
                    write: false,
                    rendered: None,
                });
            }
        }
        let mut pending = Vec::new();
        let mut pending_bytes = 0;
        for mut plan in stale.into_iter().chain(plans) {
            check_cancelled(token)?;
            if !plan.write && self.manifest.pages.get(&plan.key) == Some(&plan.page) {
                continue;
            }
            let bytes = if plan.write {
                Some(match plan.rendered.take() {
                    Some(bytes) => bytes,
                    None => rendering
                        .render(&plan.key, mapping, options.include_mermaid)?
                        .into_bytes(),
                })
            } else {
                None
            };
            let size = bytes.as_ref().map_or(0, Vec::len);
            if size > MAX_BATCH_BYTES {
                return Err(ExportError::ResourceLimit(format!(
                    "Page exceeds {MAX_BATCH_BYTES} bytes"
                )));
            }
            if !pending.is_empty()
                && (pending.len() >= MAX_BATCH_PAGES || pending_bytes + size > MAX_BATCH_BYTES)
            {
                self.publish_batch(
                    std::mem::take(&mut pending),
                    options.mode,
                    token,
                    &mut stats,
                )?;
                pending_bytes = 0;
            }
            pending_bytes += size;
            pending.push(PreparedPage { plan, bytes });
        }
        if !pending.is_empty() {
            self.publish_batch(pending, options.mode, token, &mut stats)?;
        }
        Ok(stats)
    }

    pub(super) fn publish_batch(
        &mut self,
        pages: Vec<PreparedPage>,
        mode: ExportMode,
        token: &CancellationToken,
        stats: &mut ExportStats,
    ) -> Result<(), ExportError> {
        check_cancelled(token)?;
        if pages.is_empty() {
            return Ok(());
        }
        let byte_count: usize = pages
            .iter()
            .filter_map(|page| page.bytes.as_ref())
            .map(Vec::len)
            .sum();
        if pages.len() > MAX_BATCH_PAGES || byte_count > MAX_BATCH_BYTES {
            return Err(ExportError::ResourceLimit(
                "Publication batch exceeds its count or byte budget".to_owned(),
            ));
        }
        let run_id = run_id();
        let run_path = self.vault.join(SERVICE_DIR).join("staging").join(&run_id);
        fs::create_dir(&run_path).map_err(|source| io_error(&run_path, source))?;
        let mut entries = Vec::new();
        let mut updates = BTreeMap::new();
        for page in pages {
            check_cancelled(token)?;
            if let Some(bytes) = page.bytes {
                if hash_bytes(&bytes) != page.plan.page.published_hash {
                    return Err(conflict(
                        "Rendered bytes changed after preflight",
                        vec![page.plan.page.relative_path],
                    ));
                }
                let staging_path =
                    format!("{SERVICE_DIR}/staging/{run_id}/{}.stage", entries.len());
                write_stage(&self.vault.join(&staging_path), &bytes)?;
                entries.push(IntentEntry {
                    key: page.plan.key.clone(),
                    relative_path: page.plan.page.relative_path.clone(),
                    last_published_hash: self
                        .manifest
                        .pages
                        .get(&page.plan.key)
                        .map(|page| page.published_hash.clone()),
                    expected_before: page.plan.expected_before,
                    desired_hash: page.plan.page.published_hash.clone(),
                    staging_path,
                });
            }
            if updates
                .insert(page.plan.key.clone(), page.plan.page)
                .is_some()
            {
                return Err(conflict(
                    "Duplicate identity in publication batch",
                    vec![page.plan.key],
                ));
            }
        }
        let intent = PublishIntent {
            format_version: 1,
            run_id,
            mode,
            base_manifest_revision: self.manifest.revision,
            next_manifest_revision: self.manifest.revision.checked_add(1).ok_or_else(|| {
                conflict(
                    "Manifest revision exhausted",
                    vec![MANIFEST_FILE.to_owned()],
                )
            })?,
            entries,
            updates,
        };
        let publication = self.validate_intent(&intent)?;
        self.checkpoint(Checkpoint::BeforeIntent)?;
        let intent_bytes = serde_json::to_vec_pretty(&intent)?;
        if intent_bytes.len() > MAX_BATCH_BYTES {
            return Err(ExportError::ResourceLimit(
                "Publication journal exceeds its byte budget".to_owned(),
            ));
        }
        atomic_write(
            &self.vault.join(SERVICE_DIR).join(JOURNAL_FILE),
            &intent_bytes,
            false,
        )?;
        self.checkpoint(Checkpoint::AfterIntent)?;
        self.finish_intent(&intent, publication, false, token)?;
        for entry in &intent.entries {
            match intent.updates[&entry.key].kind {
                PageKind::Pou => stats.pous_exported += 1,
                PageKind::Type => stats.types_exported += 1,
                PageKind::Index => stats.index_written = true,
            }
            stats.files_written += 1;
        }
        Ok(())
    }

    fn finish_intent(
        &mut self,
        intent: &PublishIntent,
        publication: ManifestPublication,
        recovering: bool,
        token: &CancellationToken,
    ) -> Result<(), ExportError> {
        for (index, entry) in intent.entries.iter().enumerate() {
            check_cancelled(token)?;
            let target = self.checked_target(&entry.relative_path)?;
            let current = file_hash(&target)?;
            if recovering && current.as_deref() == Some(&entry.desired_hash) {
                continue;
            }
            let allowed = match &entry.expected_before {
                ExpectedBefore::Absent => current.is_none(),
                ExpectedBefore::Hash(expected) => current.as_ref() == Some(expected),
            };
            if !allowed {
                return Err(conflict(
                    "Page differs from the publication precondition",
                    vec![entry.relative_path.clone()],
                ));
            }
            let stage = self.vault.join(&entry.staging_path);
            if let Some(parent) = stage.parent() {
                check_directory(parent)?;
            }
            let bytes = read_optional(&stage, MAX_BATCH_BYTES)?.ok_or_else(|| {
                conflict(
                    "Required recovery staging is missing",
                    vec![entry.staging_path.clone()],
                )
            })?;
            if hash_bytes(&bytes) != entry.desired_hash {
                return Err(conflict(
                    "Recovery staging hash mismatch",
                    vec![entry.staging_path.clone()],
                ));
            }
            check_cancelled(token)?;
            atomic_write(
                &target,
                &bytes,
                matches!(entry.expected_before, ExpectedBefore::Hash(_)),
            )?;
            self.checkpoint(Checkpoint::AfterPage(index))?;
        }
        check_cancelled(token)?;
        if !self.manifest_matches_disk()? {
            return Err(conflict(
                "Manifest changed during publication",
                vec![MANIFEST_FILE.to_owned()],
            ));
        }
        atomic_write(
            &self.vault.join(MANIFEST_FILE),
            &publication.bytes,
            self.manifest.revision > 0,
        )?;
        self.manifest_hash = Some(hash_bytes(&publication.bytes));
        self.manifest = publication.manifest;
        self.checkpoint(Checkpoint::AfterManifest)?;
        self.write_cache()?;
        self.checkpoint(Checkpoint::AfterCache)?;
        self.cleanup(intent)
    }

    fn write_cache(&self) -> Result<(), ExportError> {
        let path = self.vault.join(CACHE_FILE);
        check_regular_or_absent(&path)?;
        atomic_write(
            &path,
            &serde_json::to_vec_pretty(&cache_from_manifest(&self.manifest))?,
            path.exists(),
        )
    }

    fn manifest_matches_disk(&self) -> Result<bool, ExportError> {
        let bytes = read_optional(&self.vault.join(MANIFEST_FILE), MAX_MANIFEST_BYTES)?;
        let hash = bytes.as_deref().map(hash_bytes);
        if hash == self.manifest_hash {
            return Ok(true);
        }
        Ok(decode_manifest(bytes.as_deref())? == self.manifest)
    }

    fn validate_intent(&self, intent: &PublishIntent) -> Result<ManifestPublication, ExportError> {
        if intent.format_version != 1
            || intent.entries.len() > MAX_BATCH_PAGES
            || intent.updates.len() > MAX_BATCH_PAGES
            || intent.updates.is_empty()
            || intent.run_id.is_empty()
            || intent.run_id.len() > 100
            || !intent
                .run_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            || intent.base_manifest_revision.checked_add(1) != Some(intent.next_manifest_revision)
        {
            return Err(conflict(
                "Invalid publication journal header",
                vec![JOURNAL_FILE.to_owned()],
            ));
        }
        let mut keys = BTreeSet::new();
        for (index, entry) in intent.entries.iter().enumerate() {
            let Some(page) = intent.updates.get(&entry.key) else {
                return Err(conflict(
                    "Journal entry has no manifest update",
                    vec![entry.relative_path.clone()],
                ));
            };
            validate_relative_path(&entry.relative_path, page.kind)?;
            if !keys.insert(&entry.key)
                || entry.relative_path != page.relative_path
                || entry.desired_hash != page.published_hash
                || !valid_hash(&entry.desired_hash)
                || entry.staging_path
                    != format!("{SERVICE_DIR}/staging/{}/{}.stage", intent.run_id, index)
                || entry
                    .last_published_hash
                    .as_ref()
                    .is_some_and(|hash| !valid_hash(hash))
                || matches!(&entry.expected_before, ExpectedBefore::Hash(hash) if !valid_hash(hash))
            {
                return Err(conflict(
                    "Invalid publication journal entry",
                    vec![entry.relative_path.clone()],
                ));
            }
            if self.manifest.revision == intent.base_manifest_revision {
                let previous = self.manifest.pages.get(&entry.key);
                if previous.map(|page| &page.published_hash) != entry.last_published_hash.as_ref()
                    || previous.is_some_and(|page| page.relative_path != entry.relative_path)
                    || previous.is_none()
                        && !matches!(entry.expected_before, ExpectedBefore::Absent)
                    || intent.mode == ExportMode::Incremental
                        && matches!((&entry.expected_before, previous), (ExpectedBefore::Hash(expected), Some(previous)) if expected != &previous.published_hash && expected != &entry.desired_hash)
                {
                    return Err(conflict(
                        "Journal ownership or prior hash disagrees with manifest",
                        vec![entry.relative_path.clone()],
                    ));
                }
            }
        }
        let mut prospective = self.manifest.clone();
        if self.manifest.revision == intent.base_manifest_revision {
            for (key, page) in &intent.updates {
                if let Some(previous) = self.manifest.pages.get(key) {
                    if previous.relative_path != page.relative_path
                        || previous.kind != page.kind
                        || previous.stable_id != page.stable_id
                    {
                        return Err(conflict(
                            "Recovery journal changes an existing page identity",
                            vec![page.relative_path.clone()],
                        ));
                    }
                } else if !intent.entries.iter().any(|entry| {
                    entry.key == *key && matches!(entry.expected_before, ExpectedBefore::Absent)
                }) {
                    return Err(conflict(
                        "New ownership requires an absent-target publication intent",
                        vec![page.relative_path.clone()],
                    ));
                }
            }
        }
        prospective.pages.extend(intent.updates.clone());
        prospective.revision = intent.next_manifest_revision;
        validate_manifest(&prospective)?;
        let bytes = serde_json::to_vec_pretty(&prospective)?;
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err(ExportError::ResourceLimit(format!(
                "Ownership manifest exceeds {MAX_MANIFEST_BYTES} bytes"
            )));
        }
        Ok(ManifestPublication {
            manifest: prospective,
            bytes,
        })
    }

    fn cleanup(&self, intent: &PublishIntent) -> Result<(), ExportError> {
        let run_path = self
            .vault
            .join(SERVICE_DIR)
            .join("staging")
            .join(&intent.run_id);
        match fs::symlink_metadata(&run_path) {
            Ok(_) => check_directory(&run_path)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => return Err(io_error(&run_path, source)),
        }
        for (index, entry) in intent.entries.iter().enumerate() {
            let path = self.vault.join(&entry.staging_path);
            check_regular_or_absent(&path)?;
            remove_optional(&path)?;
            if index == 0 {
                self.checkpoint(Checkpoint::DuringCleanup)?;
            }
        }
        match fs::remove_dir(&run_path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => return Err(io_error(&run_path, source)),
        }
        remove_optional(&self.vault.join(SERVICE_DIR).join(JOURNAL_FILE))?;
        sync_directory(&self.vault.join(SERVICE_DIR))?;
        sync_directory(&self.vault.join(SERVICE_DIR).join("staging"))
    }

    fn checkpoint(&self, _point: Checkpoint) -> Result<(), ExportError> {
        #[cfg(test)]
        if self.fail_at == Some(_point) {
            if self.exit_on_fault {
                std::process::exit(86);
            }
            return Err(ExportError::Worker(format!(
                "Injected interruption: {_point:?}"
            )));
        }
        Ok(())
    }
}

fn read_manifest(vault: &Path) -> Result<(Manifest, Option<String>), ExportError> {
    let path = vault.join(MANIFEST_FILE);
    let bytes = read_optional(&path, MAX_MANIFEST_BYTES)?;
    let hash = bytes.as_deref().map(hash_bytes);
    Ok((decode_manifest(bytes.as_deref())?, hash))
}

fn decode_manifest(bytes: Option<&[u8]>) -> Result<Manifest, ExportError> {
    let Some(bytes) = bytes else {
        return Ok(Manifest::default());
    };
    let manifest: Manifest = serde_json::from_slice(bytes)
        .map_err(|_| conflict("Invalid ownership manifest", vec![MANIFEST_FILE.to_owned()]))?;
    if manifest.revision == 0 {
        return Err(conflict(
            "Published manifest has no revision",
            vec![MANIFEST_FILE.to_owned()],
        ));
    }
    validate_manifest(&manifest)?;
    Ok(manifest)
}

fn validate_manifest(manifest: &Manifest) -> Result<(), ExportError> {
    if manifest.format_version != 1 {
        return Err(conflict(
            "Unsupported ownership manifest format",
            vec![MANIFEST_FILE.to_owned()],
        ));
    }
    let mut paths = BTreeSet::new();
    for (key, page) in &manifest.pages {
        validate_relative_path(&page.relative_path, page.kind)?;
        if *key != page.kind.key(&page.stable_id)
            || !valid_hash(&page.published_hash)
            || !paths.insert(page.relative_path.to_ascii_lowercase())
        {
            return Err(conflict(
                "Invalid or colliding ownership manifest entry",
                vec![page.relative_path.clone()],
            ));
        }
    }
    Ok(())
}

fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn run_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    format!(
        "run-{}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

fn ensure_directory(path: &Path) -> Result<(), ExportError> {
    match fs::create_dir(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(source) => return Err(io_error(path, source)),
    }
    check_directory(path)
}

fn check_directory(path: &Path) -> Result<(), ExportError> {
    let metadata = fs::symlink_metadata(path).map_err(|source| io_error(path, source))?;
    if metadata.is_dir() && !metadata.file_type().is_symlink() {
        Ok(())
    } else {
        Err(conflict(
            "Export directory is not a regular directory",
            vec![path.display().to_string()],
        ))
    }
}

fn check_regular_or_absent(path: &Path) -> Result<(), ExportError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => Ok(()),
        Ok(_) => Err(conflict(
            "Export target is not a regular file",
            vec![path.display().to_string()],
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(io_error(path, source)),
    }
}

fn read_optional(path: &Path, limit: usize) -> Result<Option<Vec<u8>>, ExportError> {
    check_regular_or_absent(path)?;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(io_error(path, source)),
    };
    let mut bytes = Vec::new();
    file.take(u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|source| io_error(path, source))?;
    if bytes.len() > limit {
        return Err(ExportError::ResourceLimit(format!(
            "File exceeds its {limit}-byte budget: {}",
            path.display()
        )));
    }
    Ok(Some(bytes))
}

fn file_hash(path: &Path) -> Result<Option<String>, ExportError> {
    check_regular_or_absent(path)?;
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(io_error(path, source)),
    };
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = file
            .read(&mut buffer)
            .map_err(|source| io_error(path, source))?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    let mut result = String::with_capacity(64);
    for byte in digest.finalize() {
        use std::fmt::Write;
        let _ = write!(result, "{byte:02x}");
    }
    Ok(Some(result))
}

pub(super) fn write_stage(path: &Path, bytes: &[u8]) -> Result<(), ExportError> {
    let parent = path.parent().ok_or_else(|| {
        conflict(
            "Export staging path has no parent",
            vec![path.display().to_string()],
        )
    })?;
    check_directory(parent)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|source| io_error(path, source))?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(source) = result {
        let _ = fs::remove_file(path);
        return Err(io_error(path, source));
    }
    sync_directory(parent)
}

fn atomic_write(path: &Path, bytes: &[u8], replace: bool) -> Result<(), ExportError> {
    let parent = path.parent().ok_or_else(|| {
        conflict(
            "Export path has no parent",
            vec![path.display().to_string()],
        )
    })?;
    check_directory(parent)?;
    check_regular_or_absent(path)?;
    let mut temporary = NamedTempFile::new_in(parent).map_err(|source| io_error(parent, source))?;
    temporary
        .write_all(bytes)
        .map_err(|source| io_error(temporary.path(), source))?;
    temporary
        .flush()
        .map_err(|source| io_error(temporary.path(), source))?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|source| io_error(temporary.path(), source))?;
    let published = if replace {
        temporary.persist(path)
    } else {
        temporary.persist_noclobber(path)
    };
    let _file = published.map_err(|error| io_error(path, error.error))?;
    #[cfg(not(unix))]
    _file.sync_all().map_err(|source| io_error(path, source))?;
    sync_directory(parent)
}

fn remove_optional(path: &Path) -> Result<(), ExportError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(io_error(path, source)),
    }
}

fn sync_directory(path: &Path) -> Result<(), ExportError> {
    #[cfg(unix)]
    File::open(path)
        .and_then(|directory| directory.sync_all())
        .map_err(|source| io_error(path, source))?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
