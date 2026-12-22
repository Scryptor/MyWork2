//! Проверяем форму JSON до преобразования в типы. Serde допускает структуры как массивы,
//! а карты и даты при чтении теряют часть исходной информации.
use std::{cell::Cell, collections::HashSet, fmt};

use serde::de::{self, DeserializeOwned, DeserializeSeed, MapAccess, SeqAccess, Visitor};

use super::{
    MAX_DEPTH,
    ReportError::{self, *},
};

pub(super) fn parse<T: DeserializeOwned>(
    input: &[u8],
    part: &'static str,
) -> Result<T, ReportError> {
    let error = Cell::new(Json(part));
    let scan = Scan {
        field: "",
        depth: 0,
        element: false,
        detail: false,
        error: &error,
    };
    let mut reader = serde_json::Deserializer::from_slice(input);
    scan.deserialize(&mut reader).map_err(|_| error.get())?;
    reader.end().map_err(|_| Json(part))?;
    serde_json::from_slice(input).map_err(|_| Json(part))
}

#[derive(Clone, Copy)]
struct Scan<'a> {
    field: &'a str,
    depth: usize,
    element: bool,
    detail: bool,
    error: &'a Cell<ReportError>,
}

impl Scan<'_> {
    fn reject<E: de::Error>(&self, reason: ReportError) -> E {
        self.error.set(reason);
        E::custom("Недопустимый JSON")
    }
    fn enter<E: de::Error>(&self) -> Result<(), E> {
        if self.depth >= MAX_DEPTH {
            return Err(self.reject(Limit("json.depth")));
        }
        Ok(())
    }
}

impl<'de> DeserializeSeed<'de> for Scan<'_> {
    type Value = ();
    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Scan<'_> {
    type Value = ();
    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("значение JSON")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        self.enter()?;
        let mut keys = HashSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if keys.contains(&key) {
                return Err(self.reject(DuplicateKey));
            }
            map.next_value_seed(Scan {
                field: &key,
                depth: self.depth + 1,
                element: false,
                detail: self.field == "details",
                error: self.error,
            })?;
            keys.insert(key);
        }
        let object = if self.element {
            matches!(
                self.field,
                "history"
                    | "inventory"
                    | "devices"
                    | "local_packages"
                    | "checks"
                    | "extra"
                    | "limits"
                    | "phases"
                    | "channels"
                    | "events"
            )
        } else {
            matches!(
                self.field,
                "" | "baseline"
                    | "order"
                    | "collection"
                    | "groups"
                    | "machine"
                    | "driver"
                    | "details"
                    | "run"
                    | "profile"
            )
        };
        if !object {
            return Err(de::Error::custom("Лишний объект"));
        }
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        self.enter()?;
        let item = Scan {
            depth: self.depth + 1,
            element: true,
            ..self
        };
        let limit = match self.field {
            "devices" => Some((crate::MAX_DEVICES, Limit("devices"))),
            "checks" => Some((crate::MAX_CHECKS, Limit("checks"))),
            "events" => Some((super::MAX_EVENTS, Limit("events"))),
            "history" => Some((super::MAX_HISTORY, Limit("history"))),
            "channels" => Some((crate::MAX_CHANNELS, Limit("channels"))),
            "values" => Some((crate::MAX_CHANNELS, Invalid("samples.values"))),
            _ => None,
        };
        let mut count = 0;
        while seq.next_element_seed(item)?.is_some() {
            count += 1;
            if let Some((max, error)) = limit
                && count > max
            {
                return Err(self.reject(error));
            }
        }
        if self.element
            || !matches!(
                self.field,
                "history"
                    | "inventory"
                    | "devices"
                    | "hardware_ids"
                    | "compatible_ids"
                    | "local_packages"
                    | "checks"
                    | "passed"
                    | "failed"
                    | "stuck"
                    | "untested"
                    | "excluded"
                    | "extra"
                    | "targets"
                    | "requested"
                    | "started"
                    | "limits"
                    | "phases"
                    | "channels"
                    | "events"
                    | "values"
            )
        {
            return Err(de::Error::custom("Лишний массив"));
        }
        Ok(())
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<(), E> {
        let valid = match self.field {
            "started_at" | "captured_at" | "last_at" | "installed_at" => utc(value),
            "date" => date(value),
            "report_id" => value.len() == 36 && value.as_bytes()[8] == b'-',
            _ => true,
        };
        if !valid {
            return Err(E::custom("Неверная запись поля"));
        }
        Ok(())
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<(), E> {
        Ok(())
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        if self.detail {
            return Err(E::custom("Укажите значение результата"));
        }
        Ok(())
    }
}

pub(super) fn date(value: &str) -> bool {
    value.len() == 10
        && value.as_bytes()[4] == b'-'
        && value.as_bytes()[7] == b'-'
        && chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok()
}

pub(super) fn utc(value: &str) -> bool {
    matches!(value.as_bytes().get(10), Some(b'T' | b't'))
        && value.ends_with('Z')
        && chrono::DateTime::parse_from_rfc3339(value).is_ok()
}
