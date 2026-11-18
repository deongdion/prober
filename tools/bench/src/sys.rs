//! Platform-specific process-tree measurement.

use std::{process::Command, time::Instant};

use crate::RunSample;

#[cfg(windows)]
pub fn measure(mut cmd: Command, start: Instant) -> anyhow::Result<RunSample> {
    use std::{mem::zeroed, os::windows::io::AsRawHandle, ptr::null};

    use anyhow::bail;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::{
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
                QueryInformationJobObject, SetInformationJobObject,
            },
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        },
    };

    unsafe {
        let job: HANDLE = CreateJobObjectW(null(), null());
        if job.is_null() {
            bail!("CreateJobObjectW failed");
        }
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &limits as *const _ as *const _,
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );

        let mut child = cmd.spawn()?;
        let proc_handle = child.as_raw_handle() as HANDLE;
        if AssignProcessToJobObject(job, proc_handle) == 0 {
            let _ = child.kill();
            CloseHandle(job);
            bail!("AssignProcessToJobObject failed");
        }
        let status = child.wait()?;
        let wall_ms = start.elapsed().as_secs_f64() * 1000.0;

        let mut acct: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = zeroed();
        QueryInformationJobObject(
            job,
            JobObjectBasicAccountingInformation,
            &mut acct as *mut _ as *mut _,
            size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
            std::ptr::null_mut(),
        );
        let mut ext: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        QueryInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &mut ext as *mut _ as *mut _,
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            std::ptr::null_mut(),
        );
        let mut pmc: PROCESS_MEMORY_COUNTERS = zeroed();
        pmc.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        K32GetProcessMemoryInfo(proc_handle, &mut pmc, pmc.cb);
        CloseHandle(job);

        // Accounting times are in 100 ns units.
        let cpu_ms = (acct.TotalUserTime + acct.TotalKernelTime) as f64 / 10_000.0;
        Ok(RunSample {
            wall_ms,
            cpu_ms,
            peak_working_set_bytes: pmc.PeakWorkingSetSize as u64,
            peak_commit_bytes: ext.PeakJobMemoryUsed as u64,
            exit_code: status.code().unwrap_or(-1),
        })
    }
}

#[cfg(unix)]
pub fn measure(mut cmd: Command, start: Instant) -> anyhow::Result<RunSample> {
    let child = cmd.spawn()?;
    let pid = child.id() as libc::pid_t;
    let mut status = 0;
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    let r = unsafe { libc::wait4(pid, &mut status, 0, &mut usage) };
    if r < 0 {
        anyhow::bail!("wait4 failed");
    }
    std::mem::forget(child);
    let wall_ms = start.elapsed().as_secs_f64() * 1000.0;
    let tv = |t: libc::timeval| t.tv_sec as f64 * 1000.0 + t.tv_usec as f64 / 1000.0;
    // ru_maxrss: kilobytes on Linux, bytes on macOS.
    let maxrss = if cfg!(target_os = "macos") {
        usage.ru_maxrss as u64
    } else {
        usage.ru_maxrss as u64 * 1024
    };
    Ok(RunSample {
        wall_ms,
        cpu_ms: tv(usage.ru_utime) + tv(usage.ru_stime),
        peak_working_set_bytes: maxrss,
        peak_commit_bytes: 0,
        exit_code: if libc::WIFEXITED(status) {
            libc::WEXITSTATUS(status)
        } else {
            -1
        },
    })
}
