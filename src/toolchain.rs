//! Frontend/driver support. Intermediate files are private to an invocation.
use crate::Result;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

fn resolved(path: &Path) -> Result<PathBuf> {
    if path.exists() {
        return path.canonicalize().map_err(|e| e.to_string());
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok(parent
        .canonicalize()
        .map_err(|e| e.to_string())?
        .join(path.file_name().ok_or("output requires a file name")?))
}
pub fn check_outputs(inputs: &[&Path], outputs: &[&Path]) -> Result<()> {
    let inputs = inputs
        .iter()
        .map(|p| resolved(p))
        .collect::<Result<BTreeSet<_>>>()?;
    let mut seen = BTreeSet::new();
    for path in outputs {
        let path = resolved(path)?;
        if inputs.contains(&path) || !seen.insert(path) {
            return Err("output would overwrite an input or another output".into());
        }
    }
    Ok(())
}
