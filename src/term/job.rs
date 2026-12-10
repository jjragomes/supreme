//! Windows: ties each terminal's shell and its console host to Supreme, so
//! they end when Supreme ends, even when it is killed.
//!
//! ConPTY starts a `conhost.exe` and the shell as children of Supreme. When
//! Supreme is killed, nothing closes the pseudo console, and those consoles
//! stayed behind. They now go in a job object that kills its processes when
//! its last handle closes; the handle is never closed, so Windows closes it
//! when Supreme's process ends, however it ends.
//!
//! Only Supreme's direct children join the job. The job allows silent
//! breakaway, so programs the shells start (a tmux server, a Windows app
//! opened from the terminal) are not in it and keep running.

use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_QUOTA, PROCESS_TERMINATE,
};

/// When a process started, in 100 ns ticks; 0 if unknown.
unsafe fn started(process: HANDLE) -> u64 {
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    if GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) == 0 {
        return 0;
    }
    (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime)
}

/// The job, as an integer so it can live in a static. `None`: it couldn't be made.
fn job() -> Option<HANDLE> {
    static JOB: OnceLock<Option<isize>> = OnceLock::new();
    let raw = JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return None;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const core::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 {
            CloseHandle(job);
            return None;
        }
        Some(job as isize)
    });
    raw.map(|h| h as HANDLE)
}

/// Puts every process Supreme started (the consoles and shells of its
/// terminals) in the job. Call after starting a terminal; joining twice is
/// harmless.
pub fn adopt_children() {
    let Some(job) = job() else { return };
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return;
        }
        let me = GetCurrentProcessId();
        let my_start = started(GetCurrentProcess());
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap, &mut entry) != 0;
        while more {
            if entry.th32ParentProcessID == me && entry.th32ProcessID != me {
                let access = PROCESS_SET_QUOTA | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION;
                let child = OpenProcess(access, 0, entry.th32ProcessID);
                if !child.is_null() {
                    // A process keeps its parent's id after the parent exits and ids are
                    // reused: only one started after Supreme can really be its child.
                    if my_start != 0 && started(child) >= my_start {
                        AssignProcessToJobObject(job, child);
                    }
                    CloseHandle(child);
                }
            }
            more = Process32NextW(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
    }
}
