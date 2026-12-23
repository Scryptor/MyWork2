//! У обмена один запрос на соединение и короткий ответ JSON с обязательной
//! длиной. Переходов, cookies, сжатия, потоковой передачи ответов нет.
use super::{
    Error, Recipient,
    wire::{self, Failure, GRANT_HEADER, MAX_METADATA},
};
use crate::Uuid;
use serde::{Serialize, de::DeserializeOwned};
use std::{
    io::{Read, Write},
    time::Duration,
};

const MAX_HEADERS: usize = 8192;

impl Recipient {
    pub(super) fn json<T: DeserializeOwned>(
        &self,
        path: &str,
        value: &impl Serialize,
    ) -> Result<T, Error> {
        let metadata = serde_json::to_vec(value).map_err(|_| Error::InvalidIntent)?;
        if metadata.len() > MAX_METADATA {
            return Err(Error::InvalidIntent);
        }
        self.post(path, &metadata, None, &|| true)
    }

    pub(super) fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        metadata: &[u8],
        upload: Option<(Uuid, &[u8])>,
        allowed: &dyn Fn() -> bool,
    ) -> Result<T, Error> {
        let (mime, extra, body, seconds) = match upload {
            Some((grant, bytes)) => (
                "application/octet-stream",
                format!("{GRANT_HEADER}: {grant}\r\n"),
                bytes,
                100,
            ),
            None => ("application/json", String::new(), [].as_slice(), 15),
        };
        let mut channel = self.connect(Duration::from_secs(seconds))?;
        if !allowed() {
            return Err(Error::Cancelled);
        }
        let header = format!(
            "POST {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Type: {mime}\r\n{extra}Content-Length: {}\r\n\r\n",
            self.address,
            metadata.len() + body.len()
        );
        let lost = || {
            if upload.is_some() {
                Error::Unconfirmed
            } else {
                Error::Offline
            }
        };
        channel
            .write_all(header.as_bytes())
            .map_err(|_| Error::Offline)?;
        channel.write_all(metadata).map_err(|_| Error::Offline)?;
        channel
            .write_all(body)
            .and_then(|_| channel.flush())
            .map_err(|_| lost())?;
        let invalid = || {
            if path == wire::OFFER {
                Error::Incompatible
            } else {
                Error::Unconfirmed
            }
        };
        let (code, data) = response(&mut channel).ok_or_else(invalid)?;
        match code {
            200 => serde_json::from_slice(&data).map_err(|_| invalid()),
            400..=599 => match serde_json::from_slice::<Failure>(&data) {
                Ok(failure) => Err(failure.error.into()),
                Err(_) => Err(invalid()),
            },
            _ => Err(invalid()),
        }
    }
}

fn response(channel: &mut impl Read) -> Option<(u16, Vec<u8>)> {
    let mut buffer = [0; MAX_HEADERS];
    let mut used = 0;
    let (end, status, length) = loop {
        let n = channel.read(buffer.get_mut(used..)?).ok()?;
        if n == 0 {
            return None;
        }
        used += n;
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut response = httparse::Response::new(&mut headers);
        let httparse::Status::Complete(end) = response.parse(&buffer[..used]).ok()? else {
            continue;
        };
        if response.version != Some(1) {
            return None;
        }
        let mut length = None;
        let mut json = false;
        for header in response.headers.iter() {
            match header.name.to_ascii_lowercase().as_str() {
                "content-length" => {
                    if length.is_some() || !header.value.iter().all(u8::is_ascii_digit) {
                        return None;
                    }
                    length = Some(
                        std::str::from_utf8(header.value)
                            .ok()?
                            .parse::<usize>()
                            .ok()?,
                    );
                }
                "content-type" => {
                    if json || !header.value.eq_ignore_ascii_case(b"application/json") {
                        return None;
                    }
                    json = true;
                }
                "content-encoding" | "transfer-encoding" | "location" => return None,
                _ => {}
            }
        }
        let length = length?;
        if !json || !(1..=MAX_METADATA).contains(&length) || used - end > length {
            return None;
        }
        break (end, response.code?, length);
    };
    let mut data = vec![0; length];
    data[..used - end].copy_from_slice(&buffer[end..used]);
    channel.read_exact(&mut data[used - end..]).ok()?;
    Some((status, data))
}
