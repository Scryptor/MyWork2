//! Окно владеет единственным экземпляром канала. Проверка PID и сеанса обязательна
//! и при входе в UAC под другой учётной записью администратора.
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    time::Instant,
};
use windows::core::PCWSTR;
use windows_sys::Win32::{
    Foundation::{
        ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
        LocalFree, WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SDDL_REVISION_1,
        },
        GetTokenInformation, SECURITY_ATTRIBUTES, TOKEN_GROUPS, TOKEN_INFORMATION_CLASS,
        TOKEN_QUERY, TOKEN_USER, TokenLogonSid, TokenUser,
    },
    Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile,
        WriteFile,
    },
    System::{
        IO::{CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED},
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId,
            GetNamedPipeClientSessionId, PIPE_REJECT_REMOTE_CLIENTS,
        },
        RemoteDesktop::ProcessIdToSessionId,
        Threading::{
            CreateEventW, GetCurrentProcess, GetProcessId, OpenProcessToken,
            WaitForMultipleObjects, WaitForSingleObject,
        },
    },
};

use crate::{
    Uuid,
    telemetry::{MAX_FRAME, ProbeError, check_peer, frame_size},
};

pub(super) fn user_sid() -> Result<String, ProbeError> {
    // Владелец по умолчанию в TokenOwner может отличаться от TokenUser.
    token_sid(TokenUser)
}

fn token_sid(class: TOKEN_INFORMATION_CLASS) -> Result<String, ProbeError> {
    let mut data = [0usize; 64];
    let mut written = 0;
    let mut token = null_mut();
    let mut text = null_mut();
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(ProbeError::Peer);
        }
        let token = OwnedHandle::from_raw_handle(token);
        if GetTokenInformation(
            token.as_raw_handle(),
            class,
            data.as_mut_ptr().cast(),
            size_of_val(&data) as u32,
            &mut written,
        ) == 0
        {
            return Err(ProbeError::Peer);
        }
        let sid = if class == TokenUser && written >= size_of::<TOKEN_USER>() as u32 {
            (*data.as_ptr().cast::<TOKEN_USER>()).User.Sid
        } else if class == TokenLogonSid && written >= size_of::<TOKEN_GROUPS>() as u32 {
            let group = &*data.as_ptr().cast::<TOKEN_GROUPS>();
            if group.GroupCount != 1 {
                return Err(ProbeError::Peer);
            }
            group.Groups[0].Sid
        } else {
            return Err(ProbeError::Peer);
        };
        if ConvertSidToStringSidW(sid, &mut text) == 0 {
            return Err(ProbeError::Peer);
        }
        let result = PCWSTR(text).to_string().map_err(|_| ProbeError::Peer);
        LocalFree(text.cast());
        result
    }
}

pub(super) struct Pipe(OwnedHandle);

impl Pipe {
    pub fn new(session: Uuid) -> Result<Self, ProbeError> {
        let path: Vec<u16> = format!(r"\\.\pipe\MyWorkDiagnostics-{}", session.simple())
            .encode_utf16()
            .chain([0])
            .collect();
        // Один локальный экземпляр. Для смены учётной записи в UAC администратор
        // также должен быть именно запущенным процессом из того же сеанса Windows.
        let acl: Vec<u16> = format!(
            "O:{}D:P(A;;GRGW;;;{})(A;;GRGW;;;BA)",
            user_sid()?,
            token_sid(TokenLogonSid)?
        )
        .encode_utf16()
        .chain([0])
        .collect();
        let mut descriptor = null_mut();
        unsafe {
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                acl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            ) == 0
            {
                return Err(ProbeError::Peer);
            }
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            };
            let handle = CreateNamedPipeW(
                path.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                PIPE_REJECT_REMOTE_CLIENTS,
                1,
                4096,
                4096,
                0,
                &attributes,
            );
            LocalFree(descriptor);
            if handle == INVALID_HANDLE_VALUE {
                return Err(ProbeError::Unavailable);
            }
            Ok(Self(OwnedHandle::from_raw_handle(handle)))
        }
    }

    pub fn connect(&self, process: &OwnedHandle, deadline: Instant) -> Result<(), ProbeError> {
        self.io(Operation::Connect(process), deadline)?;
        let mut pid = 0;
        let mut session = 0;
        let mut peer_session = 0;
        unsafe {
            if GetNamedPipeClientProcessId(self.handle(), &mut pid) == 0
                || GetNamedPipeClientSessionId(self.handle(), &mut peer_session) == 0
                || ProcessIdToSessionId(std::process::id(), &mut session) == 0
            {
                return Err(ProbeError::Peer);
            }
            let child = process.as_raw_handle();
            check_peer(
                GetProcessId(child),
                WaitForSingleObject(child, 0) == WAIT_TIMEOUT,
                session,
                pid,
                peer_session,
            )
        }
    }

    /// Только для канала, унаследованного от загрузчика. В штатном протоколе
    /// первым кадром остаётся запрос capabilities с номером 1.
    pub fn wait_ready(&self, deadline: Instant) -> Result<(), ProbeError> {
        let mut bytes = [0; 4];
        self.read_exact(&mut bytes, deadline)?;
        if &bytes != b"MWR1" {
            return Err(ProbeError::Peer);
        }
        Ok(())
    }

    fn handle(&self) -> HANDLE {
        self.0.as_raw_handle()
    }

    pub fn exchange(&self, request: &[u8], deadline: Instant) -> Result<Vec<u8>, ProbeError> {
        if request.is_empty() || request.len() > MAX_FRAME {
            return Err(ProbeError::Invalid);
        }
        let header = (request.len() as u32).to_le_bytes();
        for mut bytes in [&header[..], request] {
            while !bytes.is_empty() {
                let sent = self.io(Operation::Write(bytes), deadline)?;
                bytes = &bytes[sent..];
            }
        }
        let mut header = [0; 4];
        self.read_exact(&mut header, deadline)?;
        let mut body = vec![0; frame_size(header)?];
        self.read_exact(&mut body, deadline)?;
        Ok(body)
    }

    fn read_exact(&self, mut bytes: &mut [u8], deadline: Instant) -> Result<(), ProbeError> {
        while !bytes.is_empty() {
            let read = self.io(Operation::Read(bytes), deadline)?;
            bytes = &mut bytes[read..];
        }
        Ok(())
    }

    fn io(&self, operation: Operation<'_>, deadline: Instant) -> Result<usize, ProbeError> {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or(ProbeError::Timeout)?;
        let wait_ms = remaining.as_nanos().div_ceil(1_000_000) as u32;
        let pipe = self.handle();
        let child = match &operation {
            Operation::Connect(process) => Some(process.as_raw_handle()),
            _ => None,
        };
        unsafe {
            let event = CreateEventW(null(), 1, 0, null());
            if event.is_null() {
                return Err(ProbeError::Unavailable);
            }
            let event = OwnedHandle::from_raw_handle(event);
            let mut ov = OVERLAPPED {
                hEvent: event.as_raw_handle(),
                ..Default::default()
            };
            // Один запрос за раз. Ни буфер, ни OVERLAPPED не освобождаются до
            // завершения операции (включая подтверждение отмены после тайм-аута).
            let result = match operation {
                Operation::Connect(_) => ConnectNamedPipe(pipe, &mut ov),
                Operation::Read(b) => {
                    ReadFile(pipe, b.as_mut_ptr(), b.len() as u32, null_mut(), &mut ov)
                }
                Operation::Write(b) => {
                    WriteFile(pipe, b.as_ptr(), b.len() as u32, null_mut(), &mut ov)
                }
            };
            if result == 0 {
                match GetLastError() {
                    ERROR_PIPE_CONNECTED if child.is_some() => return Ok(0),
                    ERROR_IO_PENDING => {}
                    _ => return Err(ProbeError::Disconnected),
                }
            }
            let mut transferred = 0;
            // Если загрузчик отказал до открытия канала, не ждём весь
            // отведённый на копирование срок. Дожидаемся отмены операции.
            if let Some(child) = child.filter(|_| result == 0) {
                let waits = [event.as_raw_handle(), child];
                let ready = WaitForMultipleObjects(2, waits.as_ptr(), 0, wait_ms);
                if ready != WAIT_OBJECT_0 {
                    CancelIoEx(pipe, &ov);
                    GetOverlappedResult(pipe, &ov, &mut transferred, 1);
                    return Err(if ready == WAIT_TIMEOUT {
                        ProbeError::Timeout
                    } else {
                        ProbeError::Disconnected
                    });
                }
            }
            if GetOverlappedResultEx(pipe, &ov, &mut transferred, wait_ms, 0) == 0 {
                let error = GetLastError();
                CancelIoEx(pipe, &ov);
                GetOverlappedResult(pipe, &ov, &mut transferred, 1);
                return Err(if error == WAIT_TIMEOUT {
                    ProbeError::Timeout
                } else {
                    ProbeError::Disconnected
                });
            }
            if Instant::now() > deadline {
                return Err(ProbeError::Timeout);
            }
            if transferred == 0 && child.is_none() {
                return Err(ProbeError::Disconnected);
            }
            Ok(transferred as usize)
        }
    }
}

enum Operation<'a> {
    Connect(&'a OwnedHandle),
    Read(&'a mut [u8]),
    Write(&'a [u8]),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn managed_runtime_must_signal_before_the_first_command() {
        use std::{fs::OpenOptions, io::Write};
        for data in [b"MWR1", b"MWR0"] {
            let session = Uuid::new_v4();
            let pipe = Pipe::new(session).unwrap();
            let name = format!(r"\\.\pipe\MyWorkDiagnostics-{}", session.simple());
            let mut other = OpenOptions::new()
                .read(true)
                .write(true)
                .open(name)
                .unwrap();
            let raw = unsafe { CreateEventW(null(), 1, 0, null()) };
            assert!(!raw.is_null());
            let process = unsafe { OwnedHandle::from_raw_handle(raw) };
            let deadline = Instant::now() + Duration::from_secs(2);
            pipe.io(Operation::Connect(&process), deadline).unwrap();
            other.write_all(data).unwrap();
            assert_eq!(pipe.wait_ready(deadline).is_ok(), data == b"MWR1");
        }
    }

    #[test]
    fn exited_bootstrap_does_not_spend_the_usb_staging_timeout() {
        let pipe = Pipe::new(Uuid::new_v4()).unwrap();
        // Сигнал вместо завершённого процесса. Никакого дочернего запуска.
        let raw = unsafe { CreateEventW(null(), 1, 1, null()) };
        assert!(!raw.is_null());
        let process = unsafe { OwnedHandle::from_raw_handle(raw) };
        let result = pipe.connect(&process, Instant::now() + Duration::from_secs(1));
        assert!(
            matches!(result, Err(ProbeError::Disconnected)),
            "{result:?}"
        );
    }
}
