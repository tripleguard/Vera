use std::{
    env, io,
    path::{Path, PathBuf},
};

pub struct Launch {
    pub root: PathBuf,
    pub packaged: bool,
}

impl Launch {
    pub fn detect() -> io::Result<Self> {
        if cfg!(debug_assertions) {
            return Ok(Self {
                root: Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../..")
                    .canonicalize()?,
                packaged: false,
            });
        }
        let exe = env::current_exe()?;
        Ok(Self {
            root: exe.parent().unwrap().join("resources/backend"),
            packaged: true,
        })
    }

    pub(crate) fn code_runtime() -> Option<vera_core::CodeRuntime> {
        let executable = env::var_os("VERA_PYTHON_EXE").map(PathBuf::from)?;
        (executable.is_absolute() && executable.is_file())
            .then_some(vera_core::CodeRuntime { executable })
    }
}

pub(crate) struct Job(windows_sys::Win32::Foundation::HANDLE);
// The job handle is owned and invalidated only by Drop.
unsafe impl Send for Job {}

impl Job {
    pub(crate) fn new() -> io::Result<Self> {
        use windows_sys::Win32::System::JobObjects::*;
        // The job is owned by the supervisor. Windows terminates its process tree
        // even if the desktop is killed before it can run ordinary cleanup.
        unsafe {
            let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(handle);
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limits) as u32,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }
    }

    pub(crate) fn assign(&self, child: &impl std::os::windows::io::AsRawHandle) -> io::Result<()> {
        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
        if unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}
