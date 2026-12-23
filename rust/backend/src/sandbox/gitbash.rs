use super::*;
use sha2::{Digest, Sha256};
const FILES: [(&str, &str); 2] = [
    (
        "bash.exe",
        "c33c40ebb006cdb5f0f651672d577fdf7c785f1141ba7ccdff9d6a1e32001417",
    ),
    (
        "msys-2.0.dll",
        "7bd333bd9d0993372623cd3386dfce42f4f470ef554a9c0dd43f87e9f1ff3f1c",
    ),
];

fn runtime() -> io::Result<PathBuf> {
    let root = std::env::current_exe()?
        .parent()
        .ok_or(io::ErrorKind::NotFound)?
        .join("runtimes/win32-x64/gitbash");
    #[cfg(debug_assertions)]
    if !root.exists() {
        return Ok(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../runtimes/win32-x64/gitbash")
        );
    }
    Ok(root)
}

pub(super) fn available() -> bool {
    source().is_some()
        && runtime().is_ok_and(|p| FILES.iter().all(|(name, _)| p.join(name).is_file()))
}
use std::{fs, io, path::Path};

pub(super) fn source() -> Option<PathBuf> {
    let bin = PathBuf::from(std::env::var_os("ProgramFiles")?).join("Git/usr/bin");
    (bin.join("bash.exe").is_file() && bin.join("msys-2.0.dll").is_file()).then_some(bin)
}

pub(super) fn prepare(
    scratch: &Path,
    temp: &Path,
    vars: &mut BTreeMap<String, String>,
) -> io::Result<(tempfile::TempDir, PathBuf)> {
    let src = source().ok_or(io::ErrorKind::NotFound)?;
    // MSYS 按运行库路径划分进程共享区。每次使用独立的只读程序副本，避免与
    // 用户的交互式 Git Bash 共享内核对象。副本在受限令牌的可写目录之外。
    let stage = tempfile::tempdir_in(scratch)?;
    let bin = stage.path().join("usr/bin");
    fs::create_dir_all(&bin)?;
    let etc = stage.path().join("etc");
    fs::create_dir(&etc)?;
    fs::write(
        etc.join("fstab"),
        "none / cygdrive binary,posix=0,noacl,user 0 0\nnone /tmp usertemp binary,posix=0,noacl 0 0\n",
    )?;
    fs::write(etc.join("nsswitch.conf"), "passwd: files\ngroup: files\n")?;
    for entry in fs::read_dir(&src)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            fs::copy(entry.path(), bin.join(entry.file_name()))?;
        }
    }
    let runtime = runtime()?;
    for (file, expected) in FILES {
        let bytes = fs::read(runtime.join(file))?;
        if format!("{:x}", Sha256::digest(&bytes)) != expected {
            return Err(io::ErrorKind::InvalidData.into());
        }
        fs::write(bin.join(file), &bytes)?;
        if file == "bash.exe" {
            fs::write(bin.join("sh.exe"), &bytes)?;
        }
    }
    let path = bin
        .to_str()
        .ok_or(io::ErrorKind::InvalidInput)?
        .trim_start_matches(r"\\?\");
    let old = vars.entry("PATH".into()).or_default();
    let git = src
        .parent()
        .and_then(Path::parent)
        .ok_or(io::ErrorKind::InvalidInput)?
        .join("cmd");
    *old = format!("{path};{};{old}", git.display());
    vars.insert(
        "HOME".into(),
        temp.to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_string(),
    );
    vars.insert("MSYS2_PATH_TYPE".into(), "inherit".into());
    Ok((stage, bin.join("bash.exe")))
}
