use super::*;
use sha2::{Digest, Sha256};
use windows_sys::Win32::Security::Authorization::*;

pub(super) struct Local(pub(super) *mut std::ffi::c_void);
impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: Calls producing Local transfer ownership of one LocalAlloc buffer.
        unsafe {
            LocalFree(self.0);
        }
    }
}
fn sid(value: &str) -> io::Result<Local> {
    let mut ptr = null_mut();
    // SAFETY: UTF-16 input lives across the call and ptr is initialized on success.
    unsafe {
        ok(ConvertStringSidToSidW(wide(value)?.as_ptr(), &mut ptr))?;
    }
    Ok(Local(ptr))
}
fn capability(path: &Path, temp: bool) -> io::Result<Local> {
    sid(&capability_name(path, temp)?)
}
fn capability_name(path: &Path, temp: bool) -> io::Result<String> {
    let canonical = path
        .to_str()
        .ok_or_else(invalid)?
        .trim_start_matches(r"\\?\")
        .to_lowercase();
    let hash = Sha256::digest(if temp {
        format!("temp:{canonical}")
    } else {
        canonical
    });
    let word = |i: usize| u32::from_le_bytes(hash[i..i + 4].try_into().unwrap());
    Ok(format!(
        "S-1-5-21-{}-{}-{}-{}",
        word(0),
        word(4),
        word(8),
        word(12).max(1)
    ))
}
fn access(s: PSID, mask: u32, mode: ACCESS_MODE, flags: u32) -> EXPLICIT_ACCESS_W {
    let mut e = EXPLICIT_ACCESS_W {
        grfAccessPermissions: mask,
        grfAccessMode: mode,
        grfInheritance: flags,
        ..Default::default()
    };
    e.Trustee.TrusteeForm = TRUSTEE_IS_SID;
    e.Trustee.ptstrName = s.cast();
    e
}
fn acl(entries: &[EXPLICIT_ACCESS_W], old: *const ACL) -> io::Result<Local> {
    let mut ptr = null_mut();
    // SAFETY: SID buffers and the optional source ACL remain owned by the caller.
    unsafe {
        status(SetEntriesInAclW(
            entries.len() as _,
            entries.as_ptr(),
            old,
            &mut ptr,
        ))?;
    }
    Ok(Local(ptr.cast()))
}
fn grant(path: &Path, cap: &Local, everyone: &Local, low: &Local, user: PSID) -> io::Result<()> {
    let name = wide(path.as_os_str())?;
    let mut descriptor = null_mut();
    let mut old = null_mut();
    // SAFETY: The descriptor owns old until both ACL updates have finished.
    unsafe {
        status(GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut old,
            null_mut(),
            &mut descriptor,
        ))?;
        let _owner = Local(descriptor);
        if old.is_null() {
            return Err(invalid());
        }
        let inherit = OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE;
        let mut entries = vec![access(cap.0, 0x120116 | 0x10000, SET_ACCESS, inherit)];
        let mut deny = false;
        for i in 0..(*old).AceCount {
            let mut raw = null_mut();
            ok(GetAce(old, i.into(), &mut raw))?;
            let header = &*raw.cast::<ACE_HEADER>();
            if header.AceType == 1 && header.AceFlags & CONTAINER_INHERIT_ACE as u8 != 0 {
                let ace = &*raw.cast::<ACCESS_DENIED_ACE>();
                if ace.Mask & 0x40 != 0
                    && EqualSid((&raw const ace.SidStart).cast_mut().cast(), everyone.0) != 0
                {
                    deny = true
                }
            }
        }
        if !deny {
            entries.push(access(everyone.0, 0x40, DENY_ACCESS, CONTAINER_INHERIT_ACE))
        }
        let rights = acl(&entries, old)?;
        let mut label = [0u32; 64];
        let ptr = label.as_mut_ptr().cast();
        ok(InitializeAcl(ptr, size_of_val(&label) as _, ACL_REVISION))?;
        ok(AddMandatoryAce(ptr, ACL_REVISION, inherit, 1, low.0))?;
        let dacl = |acl: *const ACL| {
            SetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                acl,
                null(),
            )
        };
        let label = || {
            SetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                LABEL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                null(),
                ptr,
            )
        };
        status(dacl(rights.0.cast()))?;
        // 修改强制完整性标签需要 WRITE_OWNER。仅在 Win32 5 时补当前用户非继承权限，重试后恢复。
        let result = label();
        let applied = if result == ERROR_ACCESS_DENIED {
            let retry = acl(&[access(user, 0x80000, GRANT_ACCESS, 0)], rights.0.cast())?;
            status(dacl(retry.0.cast()))?;
            let result = label();
            status(dacl(rights.0.cast()))?;
            result
        } else {
            result
        };
        if applied != 0 {
            status(dacl(old))?;
            status(applied)?;
        }
    }
    Ok(())
}
fn query(token: HANDLE, kind: TOKEN_INFORMATION_CLASS) -> io::Result<Vec<usize>> {
    let mut len = 0;
    // SAFETY: Windows reports the required byte count first. usize storage provides pointer alignment.
    unsafe {
        GetTokenInformation(token, kind, null_mut(), 0, &mut len);
        if len == 0 {
            return Err(io::Error::other(format!(
                "查询令牌 {kind} 失败 {}",
                io::Error::last_os_error()
            )));
        }
        let mut data = vec![0usize; (len as usize).div_ceil(size_of::<usize>())];
        ok(GetTokenInformation(
            token,
            kind,
            data.as_mut_ptr().cast(),
            len,
            &mut len,
        ))?;
        Ok(data)
    }
}
pub(super) fn restricted(
    root: &Path,
    temp: &Path,
    prepare: bool,
    container: Option<&Container>,
) -> io::Result<OwnedHandle> {
    let everyone = sid("S-1-1-0")?;
    let low = sid("S-1-16-4096")?;
    let workspace = capability(root, false)?;
    let private = capability(temp, true)?;
    let mut parent = null_mut();
    // SAFETY: All handles are owned immediately after successful creation. TOKEN_* buffers
    // retain the SID pointers used to construct the token until Windows has copied them.
    unsafe {
        ok(OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT,
            &mut parent,
        ))?;
        let _parent = owned(parent)?;
        let groups = query(parent, TokenLogonSid)?;
        let group = &*groups.as_ptr().cast::<TOKEN_GROUPS>();
        if group.GroupCount != 1 {
            return Err(invalid());
        }
        let user = query(parent, TokenUser)?;
        let current = (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        // MSYS 信号管道仅授予包身份。容器进程用 Windows 包及能力检查限制读写，
        // 挂起时再核实实际令牌。普通进程继续使用 WRITE_RESTRICTED。
        let mut ids = vec![everyone.0, workspace.0, private.0, group.Groups[0].Sid];
        if container.is_some() {
            ids.clear();
        }

        let restrict: Vec<_> = ids
            .into_iter()
            .map(|sid| SID_AND_ATTRIBUTES {
                Sid: sid,
                Attributes: 0,
            })
            .collect();
        let mut output = null_mut();
        ok(CreateRestrictedToken(
            parent,
            if container.is_some() {
                DISABLE_MAX_PRIVILEGE
            } else {
                WRITE_RESTRICTED | DISABLE_MAX_PRIVILEGE
            },
            0,
            null(),
            0,
            null(),
            restrict.len() as _,
            if restrict.is_empty() {
                null()
            } else {
                restrict.as_ptr()
            },
            &mut output,
        ))?;
        let token = owned(output)?;
        let label = TOKEN_MANDATORY_LABEL {
            Label: SID_AND_ATTRIBUTES {
                Sid: low.0,
                Attributes: 0x20,
            },
        };
        ok(SetTokenInformation(
            output,
            TokenIntegrityLevel,
            (&raw const label).cast(),
            size_of_val(&label) as _,
        ))?;
        let data = query(output, TokenIntegrityLevel)?;
        if EqualSid(
            (*data.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid,
            low.0,
        ) == 0
            || (container.is_none() && IsTokenRestricted(output) == 0)
        {
            return Err(invalid());
        }
        let entries = [current, workspace.0, private.0, group.Groups[0].Sid]
            .map(|s| access(s, 0x1f01ff, GRANT_ACCESS, 0));
        // 保留系统默认对象权限，仅追加受限 SID 所需权限。
        let original = query(output, TokenDefaultDacl)?;
        let rights = acl(
            &entries,
            (*original.as_ptr().cast::<TOKEN_DEFAULT_DACL>()).DefaultDacl,
        )?;
        let dacl = TOKEN_DEFAULT_DACL {
            DefaultDacl: rights.0.cast(),
        };
        ok(SetTokenInformation(
            output,
            TokenDefaultDacl,
            (&raw const dacl).cast(),
            size_of_val(&dacl) as _,
        ))?;
        if prepare {
            grant(temp, &private, &everyone, &low, current)?;
            grant(root, &workspace, &everyone, &low, current)?;
            if let Some(c) = container {
                grant_access(root, c.cap.0, 0x1301bf)?;
                grant_access(temp, c.app.0, 0x1301bf)?;
            }
        }
        Ok(token)
    }
}
pub fn grant_read(dir: &std::fs::File) -> io::Result<()> {
    if !dir.metadata()?.is_dir() {
        return Err(invalid());
    }
    let handle = dir.as_raw_handle();
    let mut descriptor = null_mut();
    let mut old = null_mut();
    let mut parent = null_mut();
    // SAFETY: The open directory pins the approved object. Both security buffers
    // remain owned until SetSecurityInfo has copied the merged DACL.
    unsafe {
        ok(OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY,
            &mut parent,
        ))?;
        let _token = owned(parent)?;
        let user = query(parent, TokenUser)?;
        let current = (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        status(GetSecurityInfo(
            handle,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut old,
            null_mut(),
            &mut descriptor,
        ))?;
        let _owner = Local(descriptor);
        if old.is_null() {
            return Err(invalid());
        }
        // FILE_GENERIC_READ | FILE_GENERIC_EXECUTE，不授予写入或删除权限。
        let rights = acl(
            &[access(
                current,
                0x1200a9,
                GRANT_ACCESS,
                OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
            )],
            old,
        )?;
        status(SetSecurityInfo(
            handle,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            rights.0.cast(),
            null(),
        ))
    }
}

pub(super) struct Container {
    pub app: PackageSid,
    pub cap: Local,
    pub internet: Local,
    pub profile: Profile,
}
pub(super) struct PackageSid(pub(super) PSID);
impl Drop for PackageSid {
    fn drop(&mut self) {
        // SAFETY: CreateAppContainerProfile 分配的包 SID 仅释放一次。
        unsafe {
            FreeSid(self.0);
        }
    }
}
pub(super) struct Profile(Vec<u16>);
impl Drop for Profile {
    fn drop(&mut self) {
        // SAFETY: 仅清理本次成功创建的临时配置，名称以 NUL 结尾。
        if unsafe { Isolation::DeleteAppContainerProfile(self.0.as_ptr()) } < 0 {
            eprintln!("临时 AppContainer 配置清理失败。");
        }
    }
}
impl Container {
    pub(super) fn new(root: &Path, temp: &Path, stage: &Path) -> io::Result<Self> {
        let identity = |path: &Path, kind: &str, n: usize| {
            let hash = Sha256::digest(format!("alembic:{kind}:{}", path.display()));
            let mut name = format!("S-1-15-{kind}");
            for word in hash.chunks_exact(4).take(n) {
                name.push_str(&format!(
                    "-{}",
                    u32::from_le_bytes(word.try_into().unwrap())
                ));
            }
            sid(&name)
        };
        let name = wide(
            &format!(
                "Alembic.{:x}",
                Sha256::digest(temp.to_string_lossy().as_bytes())
            )[..40],
        )?;
        let mut raw = null_mut();
        // SAFETY: 名称和输出指针在调用期间有效，遇到同名配置直接拒绝。
        let result = unsafe {
            Isolation::CreateAppContainerProfile(
                name.as_ptr(),
                name.as_ptr(),
                name.as_ptr(),
                null(),
                0,
                &mut raw,
            )
        };
        if result < 0 {
            return Err(io::Error::from_raw_os_error(result));
        }
        let profile = Profile(name);
        let app = PackageSid(raw);
        let cap = identity(root, "3-1024", 8)?;
        // internetClient 只允许公网客户端访问，不授予服务端、专用网络或回环豁免。
        let internet = sid("S-1-15-3-1")?;
        let container = Self {
            app,
            cap,
            profile,
            internet,
        };
        grant_access(stage, container.app.0, 0x1200a9)?;

        Ok(container)
    }
}
fn grant_access(path: &Path, who: PSID, mask: u32) -> io::Result<()> {
    let name = wide(path.as_os_str())?;
    let mut descriptor = null_mut();
    let mut old = null_mut();
    // SAFETY: 读取的描述符保留到新 DACL 已复制，身份只在当前任务中启用。
    unsafe {
        status(GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut old,
            null_mut(),
            &mut descriptor,
        ))?;
        let _guard = Local(descriptor);
        if old.is_null() {
            return Err(invalid());
        }
        let rights = acl(
            &[access(
                who,
                mask,
                SET_ACCESS,
                OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
            )],
            old,
        )?;
        status(SetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            rights.0.cast(),
            null(),
        ))?;
    }
    Ok(())
}

impl Container {
    pub(super) fn verify(&self, process: HANDLE) -> io::Result<()> {
        // SAFETY: 只查询挂起的进程，令牌及 SID 缓冲区在比较完成前一直有效。
        unsafe {
            let mut token = null_mut();
            ok(OpenProcessToken(process, TOKEN_QUERY, &mut token))?;
            let _guard = owned(token)?;
            if query(token, TokenIsAppContainer)?[0] as u32 != 1 {
                return Err(invalid());
            }
            // Windows 可以重排能力。只接受本工作区与 internetClient，拒绝缺失或额外权限。
            let caps = query(token, TokenCapabilities)?;
            let groups = &*caps.as_ptr().cast::<TOKEN_GROUPS>();
            if groups.GroupCount != 2
                || std::mem::size_of_val(&caps[..])
                    < std::mem::offset_of!(TOKEN_GROUPS, Groups)
                        + 2 * std::mem::size_of::<SID_AND_ATTRIBUTES>()
            {
                return Err(invalid());
            }
            let grants = std::slice::from_raw_parts(groups.Groups.as_ptr(), 2);
            if ![self.cap.0, self.internet.0].into_iter().all(|expected| {
                grants
                    .iter()
                    .any(|g| !g.Sid.is_null() && EqualSid(g.Sid, expected) != 0)
            }) {
                return Err(invalid());
            }
            let data = query(token, TokenAppContainerSid)?;
            let actual =
                (*data.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>()).TokenAppContainer;
            let label = query(token, TokenIntegrityLevel)?;
            if actual.is_null()
                || EqualSid(actual, self.app.0) == 0
                || EqualSid(
                    (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid,
                    sid("S-1-16-4096")?.0,
                ) == 0
            {
                return Err(invalid());
            }
        }
        Ok(())
    }
}
