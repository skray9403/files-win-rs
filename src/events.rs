use crate::file_ops::OpProgress;
use crate::thumbnails::ThumbPixels;
use std::path::PathBuf;

pub enum UiEvent {
    FsChanged(PathBuf),
    TermDirty,
    TermExited,
    ThumbReady(ThumbPixels),
    OpProgress(OpProgress),
    DirSizes(Vec<(PathBuf, u64)>),
    ShaDone(PathBuf, Result<String, String>),
}
