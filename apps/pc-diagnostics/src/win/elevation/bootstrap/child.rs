//! Исполняется только одна защищённая копия ProbeHost. В задание
//! с KILL_ON_JOB_CLOSE процесс попадает сразу при создании.
use super::{stage::Stage, *};
use crate::win::job::Job;
use windows_sys::Win32::System::{JobObjects::IsProcessInJob, Threading::*};

pub(super) fn environment(system: &Path, temp: &Path, pipe: usize) -> Option<Vec<u16>> {
    let windows = system.parent()?.to_str()?;
    let system = system.to_str()?;
    let temp = temp.to_str()?;
    // Не наследуем PATH, DOTNET_*, COMPlus_*, CORECLR_* и переменные профиля.
    Some(format!(
        "DOTNET_EnableDiagnostics=0\0MWDIAG_PIPE={pipe}\0PATH={system}\0SystemRoot={windows}\0TEMP={temp}\0TMP={temp}\0WINDIR={windows}\0\0"
    ).encode_utf16().collect())
}

pub(super) fn run(
    system: &Path,
    stage: &Stage,
    launch: BootstrapStart,
    pipe: OwnedHandle,
    owner: &OwnedHandle,
) -> Option<()> {
    let job = Job::new().ok()?;
    let job_handle = job.as_raw_handle();
    let pipe_handle = pipe.as_raw_handle();
    let executable = stage.executable();
    let mut command: Vec<u16> = format!(
        "\"{}\" {} {}",
        executable.to_str()?,
        launch.session,
        launch.owner
    )
    .encode_utf16()
    .chain([0])
    .collect();
    let variables = environment(system, &stage.temp(), pipe_handle as usize)?;
    let mut bytes = 0;
    unsafe {
        InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut bytes);
    }
    if !(1..=65536).contains(&bytes) {
        return None;
    }
    let mut memory = vec![0usize; bytes.div_ceil(size_of::<usize>())];
    let attributes = memory.as_mut_ptr().cast();
    if unsafe { InitializeProcThreadAttributeList(attributes, 2, 0, &mut bytes) } == 0 {
        return None;
    }
    let startup = STARTUPINFOEXW {
        StartupInfo: STARTUPINFOW {
            cb: size_of::<STARTUPINFOEXW>() as u32,
            ..Default::default()
        },
        lpAttributeList: attributes,
    };
    let mut info = PROCESS_INFORMATION::default();
    let created = unsafe {
        UpdateProcThreadAttribute(
            attributes,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            (&raw const pipe_handle).cast(),
            size_of::<HANDLE>(),
            null_mut(),
            null(),
        ) != 0
            && UpdateProcThreadAttribute(
                attributes,
                0,
                PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
                (&raw const job_handle).cast(),
                size_of::<HANDLE>(),
                null_mut(),
                null(),
            ) != 0
            && CreateProcessW(
                wide(&executable).as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                1,
                CREATE_SUSPENDED
                    | CREATE_NO_WINDOW
                    | EXTENDED_STARTUPINFO_PRESENT
                    | CREATE_UNICODE_ENVIRONMENT,
                variables.as_ptr().cast(),
                wide(system).as_ptr(),
                &startup.StartupInfo,
                &mut info,
            ) != 0
    };
    unsafe {
        DeleteProcThreadAttributeList(attributes);
    }
    if !created {
        return None;
    }
    drop(pipe);
    let child = unsafe { OwnedHandle::from_raw_handle(info.hProcess) };
    let thread = unsafe { OwnedHandle::from_raw_handle(info.hThread) };
    let waits = [child.as_raw_handle(), owner.as_raw_handle()];
    let mut joined = 0;
    let mut code = 1;
    let ok = process_matches(&child, &executable)
        && unsafe {
            IsProcessInJob(waits[0], job_handle, &mut joined) != 0
                && joined != 0
                && WaitForSingleObject(waits[1], 0) == WAIT_TIMEOUT
                && ResumeThread(thread.as_raw_handle()) == 1
                && WaitForMultipleObjects(2, waits.as_ptr(), 0, INFINITE) == WAIT_OBJECT_0
                && GetExitCodeProcess(waits[0], &mut code) != 0
                && code == 0
        };
    if !ok {
        // При потере окна закрытие задания завершает и зависший сборщик.
        unsafe {
            TerminateProcess(waits[0], 1);
        }
        drop(job);
        unsafe {
            WaitForSingleObject(waits[0], INFINITE);
        }
        return None;
    }
    Some(())
}
