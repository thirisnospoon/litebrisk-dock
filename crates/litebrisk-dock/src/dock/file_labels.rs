//! Labels for files shown together.

use std::collections::HashMap;
use std::path::Path;

/// The name of each file, with its folder's after it where several have the same.
pub(super) fn labels<P: AsRef<Path>>(files: &[P]) -> Vec<String> {
    let names: Vec<String> = files.iter().map(|file| name(file.as_ref())).collect();
    let mut times: HashMap<&str, usize> = HashMap::new();
    for name in &names {
        *times.entry(name).or_default() += 1;
    }
    files
        .iter()
        .zip(&names)
        .map(|(file, name)| match file.as_ref().parent() {
            Some(folder) if times[name.as_str()] > 1 => {
                format!("{name} - {}", self::name(folder))
            }
            _ => name.clone(),
        })
        .collect()
}

/// A drive has no name but its path.
fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_of_one_name_tell_their_folders() {
        let files = [
            r"C:\a\plan.txt",
            r"C:\b\plan.txt",
            r"C:\b\notes.txt",
            r"D:\plan.txt",
        ];
        assert_eq!(
            labels(&files),
            [
                "plan.txt - a",
                "plan.txt - b",
                "notes.txt",
                r"plan.txt - D:\"
            ]
        );
    }
}
