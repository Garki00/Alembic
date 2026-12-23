#![cfg(windows)]
use std::{
    ffi::OsStr,
    fs::File,
    io::{self, PipeReader, Read},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr::{null, null_mut},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::*,
    Security::*,
    System::{JobObjects::*, Threading::*},
};
mod security;
pub use security::grant_read;
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "沙盒参数或隔离状态无效")
}
fn wide(value: impl AsRef<OsStr>) -> io::Result<Vec<u16>> {
    let mut data = value.as_ref().encode_wide().collect::<Vec<_>>();
    if data.contains(&0) {
        return Err(invalid());
    }
    data.push(0);
    Ok(data)
}
#[track_caller]
fn ok(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(at(io::Error::last_os_error()))
    } else {
        Ok(())
    }
}
#[track_caller]
fn status(code: u32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(at(io::Error::from_raw_os_error(code as _)))
    }
}
unsafe fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: caller transfers the sole owning handle.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}
struct Attributes(Vec<usize>);
impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: constructed only after successful initialization.
        unsafe { DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast()) }
    }
}
pub struct Process {
    job: OwnedHandle,
    process: OwnedHandle,
    streams: Option<(PipeReader, PipeReader)>,
    _profile: Option<security::Profile>,
}
impl Process {
    pub fn start(
        root: &Path,
        cwd: &Path,
        temp: &Path,
        exe: &Path,
        args: &str,
        env: &[(String, String)],
    ) -> io::Result<Self> {
        Self::start_with_input(root, cwd, temp, exe, args, env, None, None)
    }
    pub fn start_with_input(
        root: &Path,
        cwd: &Path,
        temp: &Path,
        exe: &Path,
        args: &str,
        env: &[(String, String)],
        input: Option<io::PipeReader>,
        git_stage: Option<&Path>,
    ) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let cwd = cwd.canonicalize()?;
        let temp = temp.canonicalize()?;
        if !root.is_dir()
            || root.parent().is_none()
            || !cwd.starts_with(&root)
            || !temp.is_dir()
            || temp.starts_with(&root)
            || root.starts_with(&temp)
            || !exe.is_absolute()
        {
            return Err(invalid());
        }
        if temp.read_dir()?.next().is_some() {
            return Err(invalid());
        }
        let exe = exe.canonicalize()?;
        let command = exe
            .to_str()
            .ok_or_else(invalid)?
            .trim_start_matches(r"\\?\");
        let mut line = wide(format!("\"{command}\" {args}"))?;
        let app = wide(command)?;
        let dir = wide(
            cwd.to_str()
                .ok_or_else(invalid)?
                .trim_start_matches(r"\\?\"),
        )?;
        let mut vars = std::collections::BTreeMap::new();
        for (k, v) in env {
            if k.contains('=') || k.is_empty() {
                return Err(invalid());
            }
            vars.insert(k.to_ascii_uppercase(), v.clone());
        }
        for key in ["TMP", "TEMP", "TMPDIR"] {
            vars.insert(
                key.into(),
                temp.to_str()
                    .ok_or_else(invalid)?
                    .trim_start_matches(r"\\?\")
                    .to_string(),
            );
        }
        let mut environment = Vec::new();
        for (k, v) in vars {
            environment.extend(wide(format!("{k}={v}"))?);
        }
        environment.push(0);
        // 仅显式指定的独立 MSYS 副本使用容器，其他工具不能用文件名切换沙盒。
        let container = if let Some(stage) = git_stage {
            let stage = stage.canonicalize()?;
            if stage.parent() != temp.parent()
                || stage == temp
                || root.starts_with(&stage)
                || stage.starts_with(&root)
                || exe != stage.join("usr/bin/bash.exe")
            {
                return Err(invalid());
            }
            Some(security::Container::new(&root, &temp, &stage)?)
        } else {
            None
        };
        let count = if container.is_some() { 2 } else { 1 };
        let token = security::restricted(&root, &temp, true, container.as_ref())?;
        let stdin: Box<dyn AsRawHandle> = match input {
            Some(reader) => Box::new(reader),
            None => Box::new(File::open("NUL")?),
        };
        let (stdout, out) = io::pipe()?;
        let (stderr, err) = io::pipe()?;
        // SAFETY: Only three duplicated standard handles may be inherited. All pointed-to
        // buffers live until CreateProcessAsUserW returns. The child starts suspended.
        unsafe {
            let duplicate = |f: &dyn AsRawHandle| {
                let mut h = null_mut();
                ok(DuplicateHandle(
                    GetCurrentProcess(),
                    f.as_raw_handle(),
                    GetCurrentProcess(),
                    &mut h,
                    0,
                    1,
                    DUPLICATE_SAME_ACCESS,
                ))?;
                owned(h)
            };
            let streams = [duplicate(&*stdin)?, duplicate(&out)?, duplicate(&err)?];
            let handles = streams.each_ref().map(|f| f.as_raw_handle());
            let mut bytes = 0;
            InitializeProcThreadAttributeList(null_mut(), count, 0, &mut bytes);
            if bytes == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
            let ptr = storage.as_mut_ptr().cast();
            ok(InitializeProcThreadAttributeList(ptr, count, 0, &mut bytes))?;
            let _attrs = Attributes(storage);
            ok(UpdateProcThreadAttribute(
                ptr,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                handles.as_ptr().cast(),
                size_of_val(&handles),
                null_mut(),
                null_mut(),
            ))?;
            let mut grants = [SID_AND_ATTRIBUTES::default(); 2];
            let mut caps = SECURITY_CAPABILITIES::default();
            if let Some(c) = &container {
                for (grant, sid) in grants.iter_mut().zip([c.cap.0, c.internet.0]) {
                    grant.Sid = sid;
                    grant.Attributes = 4;
                }
                caps.AppContainerSid = c.app.0;
                caps.Capabilities = grants.as_mut_ptr();
                caps.CapabilityCount = grants.len() as u32;
                ok(UpdateProcThreadAttribute(
                    ptr,
                    0,
                    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize,
                    (&raw const caps).cast(),
                    size_of_val(&caps),
                    null_mut(),
                    null_mut(),
                ))?;
            }
            let mut si = STARTUPINFOEXW::default();
            si.StartupInfo.cb = size_of_val(&si) as _;
            si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            si.StartupInfo.hStdInput = handles[0];
            si.StartupInfo.hStdOutput = handles[1];
            si.StartupInfo.hStdError = handles[2];
            si.lpAttributeList = ptr;
            let job = owned(CreateJobObjectW(null(), null()))?;
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            ok(SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as _,
            ))?;
            let mut pi = PROCESS_INFORMATION::default();
            ok(CreateProcessAsUserW(
                token.as_raw_handle(),
                app.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                1,
                CREATE_SUSPENDED
                    | CREATE_NO_WINDOW
                    | CREATE_UNICODE_ENVIRONMENT
                    | EXTENDED_STARTUPINFO_PRESENT,
                environment.as_ptr().cast(),
                dir.as_ptr(),
                &si.StartupInfo,
                &mut pi,
            ))?;
            let process = owned(pi.hProcess)?;
            let _thread = owned(pi.hThread)?;
            // 必须在首条用户指令之前纳入作业。绑定失败立即终止，不允许无约束运行。
            if AssignProcessToJobObject(job.as_raw_handle(), pi.hProcess) == 0 {
                let error = io::Error::last_os_error();
                TerminateProcess(pi.hProcess, 1);
                return Err(error);
            }
            if let Some(c) = &container {
                c.verify(pi.hProcess)?;
            }
            if ResumeThread(pi.hThread) == u32::MAX {
                return Err(io::Error::last_os_error());
            }
            Ok(Self {
                _profile: container.map(|c| c.profile),
                job,
                process,
                streams: Some((stdout, stderr)),
            })
        }
    }
    pub fn pid(&self) -> u32 {
        // SAFETY: process is held open for the duration of the query.
        unsafe { GetProcessId(self.process.as_raw_handle()) }
    }
    pub fn take_streams(&mut self) -> Option<(PipeReader, PipeReader)> {
        self.streams.take()
    }
    pub fn wait(&self, timeout: Duration) -> io::Result<Option<u32>> {
        // SAFETY: the process handle remains owned through both calls.
        unsafe {
            let h = self.process.as_raw_handle();
            match WaitForSingleObject(h, timeout.as_millis().min(u128::from(u32::MAX - 1)) as u32) {
                WAIT_TIMEOUT => Ok(None),
                WAIT_OBJECT_0 => {
                    let mut code = 0;
                    ok(GetExitCodeProcess(h, &mut code))?;
                    Ok(Some(code))
                }
                _ => Err(io::Error::last_os_error()),
            }
        }
    }
    pub fn terminate(&self) -> io::Result<()> {
        // SAFETY: this job is private and cannot be inherited.
        unsafe { ok(TerminateJobObject(self.job.as_raw_handle(), 1)) }
    }
    pub fn finish(self) -> io::Result<(u32, String, String)> {
        let code = self.wait(Duration::ZERO)?.ok_or_else(invalid)?;
        self.terminate()?;
        let Some((stdout, stderr)) = self.streams else {
            return Err(invalid());
        };
        let read = |f: PipeReader| -> io::Result<String> {
            let mut bytes = vec![];
            f.take(1048576).read_to_end(&mut bytes)?;
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        };
        Ok((code, read(stdout)?, read(stderr)?))
    }
}
#[track_caller]
fn at(err: io::Error) -> io::Error {
    let line = std::panic::Location::caller();
    io::Error::new(err.kind(), format!("{}:{} {err}", line.file(), line.line()))
}
pub fn available() -> bool {
    security::restricted(
        Path::new("workspace-probe"),
        Path::new("temp-probe"),
        false,
        None,
    )
    .is_ok()
}
