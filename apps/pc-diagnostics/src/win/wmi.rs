//! Только локальные запросы из исходного кода. Вызывать на рабочем потоке.
//! Даже с WBEM_FLAG_CONNECT_USE_MAX_WAIT подключение способно пережить срок опроса.
use crate::telemetry::ReadingStatus;
use std::time::Instant;
use windows::{
    Win32::{
        Foundation::E_ACCESSDENIED,
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoSetProxyBlanket, CoUninitialize, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
            },
            Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE},
            Variant::{VARIANT, VT_BSTR, VT_R4, VT_R8},
            Wmi::{
                IWbemClassObject, IWbemLocator, IWbemServices, WBEM_E_ACCESS_DENIED,
                WBEM_E_INVALID_CLASS, WBEM_E_INVALID_NAMESPACE, WBEM_E_PROVIDER_NOT_FOUND,
                WBEM_FLAG_CONNECT_USE_MAX_WAIT, WBEM_FLAG_FORWARD_ONLY,
                WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_S_TIMEDOUT, WbemLocator,
            },
        },
    },
    core::{BSTR, Error, PCWSTR},
};

fn status(error: Error) -> ReadingStatus {
    let code = error.code();
    if code == E_ACCESSDENIED || code.0 == WBEM_E_ACCESS_DENIED.0 {
        ReadingStatus::Denied
    } else if [
        WBEM_E_INVALID_NAMESPACE.0,
        WBEM_E_INVALID_CLASS.0,
        WBEM_E_PROVIDER_NOT_FOUND.0,
    ]
    .contains(&code.0)
    {
        ReadingStatus::Unsupported
    } else {
        ReadingStatus::Error
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // Поле с интерфейсом освобождается раньше этого поля.
        unsafe { CoUninitialize() };
    }
}

pub(crate) struct LocalWmi {
    services: IWbemServices,
    _apartment: Apartment,
}

impl LocalWmi {
    pub fn connect(namespace: &'static str) -> Result<Self, ReadingStatus> {
        if !namespace.starts_with("root\\")
            || !namespace
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'\\' | b'_'))
        {
            return Err(ReadingStatus::Error);
        }
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .map_err(status)?;
            let apartment = Apartment;
            let locator: IWbemLocator =
                CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).map_err(status)?;
            let empty = BSTR::new();
            let services = locator
                .ConnectServer(
                    &BSTR::from(namespace),
                    &empty,
                    &empty,
                    &empty,
                    WBEM_FLAG_CONNECT_USE_MAX_WAIT.0,
                    &empty,
                    None,
                )
                .map_err(status)?;
            CoSetProxyBlanket(
                &services,
                RPC_C_AUTHN_WINNT,
                RPC_C_AUTHZ_NONE,
                PCWSTR::null(),
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )
            .map_err(status)?;
            Ok(Self {
                services,
                _apartment: apartment,
            })
        }
    }

    pub fn query<T>(
        &self,
        wql: &'static str,
        deadline: Instant,
        max_rows: usize,
        mut map: impl FnMut(&Row) -> T,
    ) -> Result<Vec<T>, ReadingStatus> {
        let enumerator = unsafe {
            self.services
                .ExecQuery(
                    &BSTR::from("WQL"),
                    &BSTR::from(wql),
                    WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                    None,
                )
                .map_err(status)?
        };
        let mut rows = Vec::new();
        loop {
            let time = deadline
                .checked_duration_since(Instant::now())
                .ok_or(ReadingStatus::Timeout)?;
            let mut slot = [None];
            let mut count = 0;
            let result = unsafe {
                enumerator.Next(
                    time.as_millis().min(i32::MAX as u128) as i32,
                    &mut slot,
                    &mut count,
                )
            };
            result.ok().map_err(status)?;
            if result.0 == WBEM_S_TIMEDOUT.0 || Instant::now() > deadline {
                return Err(ReadingStatus::Timeout);
            }
            if count == 0 {
                return Ok(rows);
            }
            if rows.len() >= max_rows {
                return Err(ReadingStatus::Error);
            }
            let row = Row(slot[0].take().ok_or(ReadingStatus::Error)?);
            rows.push(map(&row));
        }
    }
}

pub(crate) struct Row(IWbemClassObject);
impl Row {
    pub fn value(&self, field: PCWSTR) -> Option<VARIANT> {
        let mut v = VARIANT::default();
        unsafe { self.0.Get(field, 0, &mut v, None, None).ok()? };
        Some(v)
    }

    pub fn text(&self, field: PCWSTR) -> Option<String> {
        let v = self.value(field)?;
        if v.vt() != VT_BSTR {
            return None;
        }
        let text = BSTR::try_from(&v).ok()?;
        (text.len() <= 512).then(|| text.to_string())
    }

    pub fn float(&self, field: PCWSTR) -> Option<f64> {
        let v = self.value(field)?;
        if !matches!(v.vt(), VT_R4 | VT_R8) {
            return None;
        }
        f64::try_from(&v).ok()
    }
}
