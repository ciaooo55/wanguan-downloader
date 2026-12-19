//! Task directories and publication paths.

use super::TaskSpec;
use std::fs;
use std::path::{Path, PathBuf};

pub(super) const TASK_CACHE_DIR: &str = ".wanguan-tasks";

#[derive(Debug, Clone)]
pub struct TaskPaths {
    pub output: PathBuf,
    pub final_output: PathBuf,
    pub control: PathBuf,
    pub progress: PathBuf,
}

impl TaskPaths {
    pub fn for_task(task_id: &str, spec: &TaskSpec) -> Result<Self, String> {
        super::validate_filename(&spec.filename)?;
        let task_dir = Self::task_dir_for(task_id, spec)?;
        let root = Self::download_root(spec);
        let final_name = Self::output_filename(spec);
        let mut final_output = root.join(&final_name);
        if let Some(source) = spec.local_source_path.as_deref() {
            if let (Ok(source_canon), Ok(output_canon)) =
                (fs::canonicalize(source), fs::canonicalize(&final_output))
            {
                if source_canon == output_canon {
                    let source_name = Path::new(&final_name);
                    let stem = source_name
                        .file_stem()
                        .and_then(|value| value.to_str())
                        .unwrap_or("download");
                    let extension = source_name
                        .extension()
                        .and_then(|value| value.to_str())
                        .filter(|value| !value.is_empty());
                    let mut sequence = 2u64;
                    loop {
                        let candidate_name = match extension {
                            Some(extension) => format!("{stem} ({sequence}).{extension}"),
                            None => format!("{stem} ({sequence})"),
                        };
                        let candidate = root.join(candidate_name);
                        if !candidate.exists() {
                            final_output = candidate;
                            break;
                        }
                        sequence = sequence.saturating_add(1);
                    }
                }
            }
        }
        Ok(Self {
            output: task_dir.join("payload.downloading"),
            final_output,
            control: task_dir.join("control"),
            progress: task_dir.join("progress.json"),
        })
    }

    pub(crate) fn output_filename(spec: &TaskSpec) -> String {
        wanguan_client::media_ext::download_output_filename(
            &spec.filename,
            &spec.url,
            spec.resource_kind,
            !spec.audio_url.trim().is_empty(),
        )
    }

    pub(crate) fn output_filename_candidates(
        spec: &TaskSpec,
        hls_remux_ts_to_mp4: bool,
    ) -> Vec<String> {
        wanguan_client::media_ext::download_output_filename_candidates(
            &spec.filename,
            &spec.url,
            spec.resource_kind,
            !spec.audio_url.trim().is_empty(),
            hls_remux_ts_to_mp4,
        )
    }

    fn download_root(spec: &TaskSpec) -> PathBuf {
        if !spec.download_dir.trim().is_empty() {
            PathBuf::from(&spec.download_dir)
        } else if let Some(root) = std::env::var_os("WANGUAN_DOWNLOAD_DIR") {
            PathBuf::from(root)
        } else {
            PathBuf::from("downloads")
        }
    }

    /// The task's working directory, derived without touching the filesystem
    /// (unlike [`Self::for_task`], which may canonicalize a local source).
    pub(crate) fn task_dir_for(task_id: &str, spec: &TaskSpec) -> Result<PathBuf, String> {
        if task_id.is_empty() || task_id.contains(['/', '\\', ':']) || matches!(task_id, "." | "..")
        {
            return Err("invalid task directory identifier".into());
        }
        let work_root = if spec.work_dir.trim().is_empty() {
            Self::download_root(spec)
        } else {
            PathBuf::from(&spec.work_dir)
        };
        Ok(work_root.join(TASK_CACHE_DIR).join(task_id))
    }

    // 早期 1.0.0 使用的缓存可能与别的软件共用，只允许读取当前任务的断点。
    pub(super) fn legacy_checkpoint_dir(&self) -> Option<PathBuf> {
        let dir = self.task_dir();
        let root = dir.parent()?.parent()?;
        let legacy = root.join(".hls-tasks").join(dir.file_name()?);
        if !legacy.is_absolute()
            || super::reject_path_escape(&legacy.to_string_lossy()).is_err()
            || super::validate_owned_task_directory(&dir).is_err()
            || legacy.ancestors().any(|path| {
                !fs::symlink_metadata(path)
                    .is_ok_and(|meta| meta.is_dir() && !super::is_link_metadata(&meta))
            })
        {
            return None;
        }
        Some(legacy)
    }

    pub fn prepare(&self) -> Result<(), String> {
        if let Some(parent) = self.output.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("create task directory: {error}"))?;
        }
        if let Some(parent) = self.final_output.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("create output directory: {error}"))?;
        }
        if !self.control.exists() {
            fs::write(&self.control, "run")
                .map_err(|error| format!("write task control: {error}"))?;
        }
        Ok(())
    }

    pub(super) fn prepare_start(&self) -> Result<(), String> {
        self.prepare()?;
        // 保留临时文件时，上次发布的标记不能用于本轮下载的崩溃恢复。
        match fs::remove_file(self.task_dir().join("published.path")) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(error.to_string())
            }
            _ => {}
        }
        super::clear_internal_teardown_control(&self.control);
        self.set_control("run")
    }

    pub fn set_control(&self, value: &str) -> Result<(), String> {
        // 运行中的任务同时更新进程内控制令牌；文件仍写入，供崩溃恢复和外部工具读取。
        crate::task_control::set(&self.control, value)
    }

    pub fn task_dir(&self) -> PathBuf {
        self.output
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.output.clone())
    }

    pub fn publish(&self) -> Result<(), String> {
        self.publish_with("overwrite", false).map(|_| ())
    }

    pub fn publish_with(&self, policy: &str, keep_temp: bool) -> Result<PathBuf, String> {
        crate::output_path::publish_file(&self.output, &self.final_output, policy, keep_temp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_checkpoint_must_match_resource_validator_and_persisted_progress() {
        let root = tempfile::tempdir().unwrap();
        let spec = TaskSpec {
            download_dir: root.path().to_string_lossy().into_owned(),
            url: "https://example.test/file.zip".into(),
            filename: "file.zip".into(),
            etag: "\"v1\"".into(),
            ..Default::default()
        };
        let (mut job, paths) = crate::download_worker::build_job("task-1", &spec).unwrap();
        let legacy = root.path().join(".hls-tasks/task-1");
        fs::create_dir_all(&legacy).unwrap();
        let legacy = paths.legacy_checkpoint_dir().unwrap();
        let source = legacy.join("payload.downloading");
        fs::write(&source, b"abcXef").unwrap();
        let checkpoint = serde_json::json!({
            "version": 2, "resource_key": job.resource_key, "etag": spec.etag,
            "total": 6, "ranges": [[0,2],[4,5]]
        });
        fs::write(
            legacy.join(crate::range_cache::FILE_NAME),
            checkpoint.to_string(),
        )
        .unwrap();
        use crate::http_engine::{checkpoint_progress, import_legacy_checkpoint};
        job.etag = "\"v2\"".into();
        import_legacy_checkpoint(&job, &legacy, (5, 6)).unwrap();
        job.etag = spec.etag.clone();
        import_legacy_checkpoint(&job, &legacy, (4, 6)).unwrap();
        assert!(!paths.output.exists());
        import_legacy_checkpoint(&job, &legacy, (5, 6)).unwrap();
        assert_eq!(checkpoint_progress(&job), Some((5, 6)));
        assert_eq!(fs::read(&paths.output).unwrap(), b"abc\0ef");
        assert_eq!(fs::read(&source).unwrap(), b"abcXef");
    }
}
