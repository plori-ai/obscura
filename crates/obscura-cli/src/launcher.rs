use std::path::{Path, PathBuf};

pub const HOP_GUARD_VAR: &str = "OBSCURA_V3_HOP";

pub fn v3_sibling(exe: &Path) -> Option<PathBuf> {
    let mut name = exe.file_name()?.to_os_string();
    name.push("-v3");
    Some(exe.with_file_name(name))
}

pub fn v3_target(
    built_with_avx2: bool,
    cpu_has_v3: bool,
    guard_set: bool,
    exe: &Path,
    is_executable: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    if built_with_avx2 || guard_set || !cpu_has_v3 {
        return None;
    }
    v3_sibling(exe).filter(|path| is_executable(path))
}

#[cfg(all(target_arch = "x86_64", unix))]
fn cpu_has_v3() -> bool {
    std::arch::is_x86_feature_detected!("avx")
        && std::arch::is_x86_feature_detected!("avx2")
        && std::arch::is_x86_feature_detected!("bmi1")
        && std::arch::is_x86_feature_detected!("bmi2")
        && std::arch::is_x86_feature_detected!("fma")
        && std::arch::is_x86_feature_detected!("f16c")
        && std::arch::is_x86_feature_detected!("lzcnt")
        && std::arch::is_x86_feature_detected!("movbe")
        && std::arch::is_x86_feature_detected!("xsave")
}

#[cfg(all(target_arch = "x86_64", unix))]
fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(all(target_arch = "x86_64", unix))]
pub fn hop_to_v3_build() {
    use std::os::unix::process::CommandExt;

    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let guard_set = std::env::var_os(HOP_GUARD_VAR).is_some();
    let target = v3_target(
        cfg!(target_feature = "avx2"),
        cpu_has_v3(),
        guard_set,
        &exe,
        is_executable_file,
    );
    if let Some(target) = target {
        let _ = std::process::Command::new(target)
            .args(std::env::args_os().skip(1))
            .env(HOP_GUARD_VAR, "1")
            .exec();
    }
}

#[cfg(not(all(target_arch = "x86_64", unix)))]
pub fn hop_to_v3_build() {}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = "/opt/obscura/obscura";
    const SIBLING: &str = "/opt/obscura/obscura-v3";

    fn present(path: &Path) -> bool {
        path == Path::new(SIBLING)
    }

    #[test]
    fn hops_when_sibling_present_and_cpu_capable() {
        let target = v3_target(false, true, false, Path::new(EXE), present);
        assert_eq!(target, Some(PathBuf::from(SIBLING)));
    }

    #[test]
    fn stays_when_sibling_missing() {
        assert_eq!(v3_target(false, true, false, Path::new(EXE), |_| false), None);
    }

    #[test]
    fn stays_when_already_built_with_avx2() {
        assert_eq!(v3_target(true, true, false, Path::new(EXE), present), None);
    }

    #[test]
    fn stays_when_guard_is_set() {
        assert_eq!(v3_target(false, true, true, Path::new(EXE), present), None);
    }

    #[test]
    fn stays_when_cpu_lacks_v3() {
        assert_eq!(v3_target(false, false, false, Path::new(EXE), present), None);
    }

    #[test]
    fn sibling_follows_the_own_file_name() {
        assert_eq!(
            v3_sibling(Path::new("/x/obscura-stealth")),
            Some(PathBuf::from("/x/obscura-stealth-v3"))
        );
    }
}
