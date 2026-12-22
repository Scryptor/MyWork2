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
                RPC_C_AUTHN_LEVEL_PKT_PRIVACY, RPC_C_IMP_LEVEL_IMPERSONATE,
            },
            Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE},
            Variant::{
                VARIANT, VT_BOOL, VT_BSTR, VT_EMPTY, VT_I1, VT_I2, VT_I4, VT_I8, VT_INT, VT_NULL,
                VT_R4, VT_R8, VT_UI1, VT_UI2, VT_UI4, VT_UI8, VT_UINT,
            },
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
                if namespace.starts_with(r"root\cimv2\Security\") {
                    RPC_C_AUTHN_LEVEL_PKT_PRIVACY
                } else {
                    RPC_C_AUTHN_LEVEL_CALL
                },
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
        if Instant::now() >= deadline {
            return Err(ReadingStatus::Timeout);
        }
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
    fn value(&self, field: PCWSTR) -> Result<Option<VARIANT>, ReadingStatus> {
        let mut v = VARIANT::default();
        unsafe { self.0.Get(field, 0, &mut v, None, None).map_err(status)? };
        Ok((!matches!(v.vt(), VT_EMPTY | VT_NULL)).then_some(v))
    }

    pub fn text(&self, field: PCWSTR) -> Result<Option<String>, ReadingStatus> {
        self.value(field)?.as_ref().map(variant_text).transpose()
    }

    pub fn float(&self, field: PCWSTR) -> Result<Option<f64>, ReadingStatus> {
        self.value(field)?.as_ref().map(variant_float).transpose()
    }

    pub fn uint(&self, field: PCWSTR) -> Result<Option<u64>, ReadingStatus> {
        self.value(field)?.as_ref().map(variant_uint).transpose()
    }

    pub fn flag(&self, field: PCWSTR) -> Result<Option<bool>, ReadingStatus> {
        self.value(field)?.as_ref().map(variant_flag).transpose()
    }

    pub fn string(&self, field: PCWSTR) -> Result<String, crate::MissingReason> {
        crate::inventory::map_property(self.text(field))
            .map(|s| s.trim().to_owned())
            .and_then(|s| {
                if s.is_empty() {
                    Err(crate::MissingReason::Absent)
                } else {
                    Ok(s)
                }
            })
    }

    pub fn number(&self, field: PCWSTR) -> Result<u64, crate::MissingReason> {
        crate::inventory::map_property(self.uint(field))
    }
}

// Для уже типизированных свойств не вызываем преобразования propsys:
// системные функции могут менять смысл значения или не поддерживаться.
// Каждое чтение поля union ниже защищено точным совпадением тега VARTYPE.
fn variant_text(v: &VARIANT) -> Result<String, ReadingStatus> {
    if v.vt() != VT_BSTR {
        return Err(ReadingStatus::Error);
    }
    let text = unsafe { &v.Anonymous.Anonymous.Anonymous.bstrVal };
    if text.len() > 512 {
        return Err(ReadingStatus::Error);
    }
    String::from_utf16(text).map_err(|_| ReadingStatus::Error)
}

fn variant_uint(v: &VARIANT) -> Result<u64, ReadingStatus> {
    let d = unsafe { &v.Anonymous.Anonymous.Anonymous };
    let unsigned = |x: i64| u64::try_from(x).map_err(|_| ReadingStatus::Error);
    unsafe {
        match v.vt() {
            VT_UI8 => Ok(d.ullVal),
            VT_UI4 => Ok(d.ulVal.into()),
            VT_UINT => Ok(d.uintVal.into()),
            VT_UI2 => Ok(d.uiVal.into()),
            VT_UI1 => Ok(d.bVal.into()),
            VT_I8 => unsigned(d.llVal),
            VT_I4 => unsigned(d.lVal.into()),
            VT_INT => unsigned(d.intVal.into()),
            VT_I2 => unsigned(d.iVal.into()),
            VT_I1 => unsigned(d.cVal.into()),
            VT_BSTR => {
                let text = variant_text(v)?;
                if text.len() > 20 || !text.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(ReadingStatus::Error);
                }
                text.parse().map_err(|_| ReadingStatus::Error)
            }
            _ => Err(ReadingStatus::Error),
        }
    }
}

fn variant_flag(v: &VARIANT) -> Result<bool, ReadingStatus> {
    if v.vt() != VT_BOOL {
        return Err(ReadingStatus::Error);
    }
    match unsafe { v.Anonymous.Anonymous.Anonymous.boolVal.0 } {
        -1 => Ok(true),
        0 => Ok(false),
        _ => Err(ReadingStatus::Error),
    }
}

fn variant_float(v: &VARIANT) -> Result<f64, ReadingStatus> {
    unsafe {
        let d = &v.Anonymous.Anonymous.Anonymous;
        match v.vt() {
            VT_R4 => Ok(f64::from(d.fltVal)),
            VT_R8 => Ok(d.dblVal),
            _ => Err(ReadingStatus::Error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_variant_preserves_values_without_implicit_conversion() {
        assert_eq!(variant_uint(&VARIANT::from(0u8)), Ok(0));
        assert_eq!(variant_uint(&VARIANT::from(u16::MAX)), Ok(65535));
        assert_eq!(variant_uint(&VARIANT::from(4500i32)), Ok(4500));
        assert_eq!(
            variant_uint(&VARIANT::from(-1i32)),
            Err(ReadingStatus::Error)
        );
        assert_eq!(
            variant_uint(&VARIANT::from("18446744073709551615")),
            Ok(u64::MAX)
        );
        assert!(variant_uint(&VARIANT::from("18446744073709551616")).is_err());
        assert!(variant_uint(&VARIANT::from("5.7")).is_err());
        assert_eq!(variant_text(&VARIANT::from("Тест")).unwrap(), "Тест");
        assert!(variant_text(&VARIANT::from(42u32)).is_err());
        assert_eq!(variant_flag(&VARIANT::from(false)), Ok(false));
        assert_eq!(variant_flag(&VARIANT::from(true)), Ok(true));
        assert!(variant_flag(&VARIANT::from(1u8)).is_err());
        assert_eq!(variant_float(&VARIANT::from(2.5f32)), Ok(2.5));
        assert_eq!(variant_float(&VARIANT::from(4.5f64)), Ok(4.5));
        assert!(variant_float(&VARIANT::from("4.5")).is_err());
    }
}
