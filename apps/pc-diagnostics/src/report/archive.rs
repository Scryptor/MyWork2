use std::io::{BufRead, BufReader, BufWriter, Cursor, Read, Seek, SeekFrom, Write};

use flate2::{CrcReader, read::DeflateDecoder};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use super::{
    MAX_ARCHIVE_BYTES, MAX_LINE_BYTES, MAX_REPORT_BYTES, MAX_SAMPLE_ROWS, MAX_SAMPLES_BYTES,
    ReportError::{self, *},
    json, validate,
};
use crate::{Report, Sample};

const REPORT: &str = "report.json";
const SAMPLES: &str = "samples.ndjson";

struct Budget<W> {
    writer: W,
    remaining: usize,
}

impl<W: Write> Write for Budget<W> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let written = self.writer.write(&data[..data.len().min(self.remaining)])?;
        self.remaining -= written;
        Ok(written)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.writer.flush()
    }
}

pub(super) fn write_report(output: impl Write, report: &Report) -> Result<(), ReportError> {
    let mut budget = Budget {
        writer: output,
        remaining: MAX_REPORT_BYTES,
    };
    serde_json::to_writer(&mut budget, report).map_err(|_| {
        if budget.remaining == 0 {
            Limit(REPORT)
        } else {
            Io
        }
    })
}

pub(super) fn write_samples(mut output: impl Write, rows: &[Sample]) -> Result<(), ReportError> {
    let mut remaining = MAX_SAMPLES_BYTES;
    let mut line = Vec::new();
    for row in rows {
        line.clear();
        serde_json::to_writer(&mut line, row).map_err(|_| Io)?;
        if line.len() > MAX_LINE_BYTES {
            return Err(Limit("samples.line"));
        }
        line.push(b'\n');
        remaining = remaining.checked_sub(line.len()).ok_or(Limit(SAMPLES))?;
        output.write_all(&line).map_err(|_| Io)?;
    }
    Ok(())
}

pub fn encode(report: &Report) -> Result<Vec<u8>, ReportError> {
    validate::content(report)?;
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    // Снимок одной редакции побайтово одинаков на всех ОС.
    let options = SimpleFileOptions::default()
        .system(zip::System::Dos)
        .unix_permissions(0o644)
        .last_modified_time(zip::DateTime::default())
        .compression_method(CompressionMethod::Deflated);
    writer.start_file(REPORT, options).map_err(|_| Io)?;
    let mut buffered = BufWriter::new(&mut writer);
    write_report(&mut buffered, report)?;
    buffered.into_inner().map_err(|_| Io)?;
    writer.start_file(SAMPLES, options).map_err(|_| Io)?;
    write_samples(&mut writer, &report.samples)?;
    let bytes = writer.finish().map_err(|_| Io)?.into_inner();
    if bytes.len() > MAX_ARCHIVE_BYTES {
        return Err(Limit("archive"));
    }
    Ok(bytes)
}

fn short(bytes: &[u8], offset: usize) -> u64 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap()).into()
}

fn long(bytes: &[u8], offset: usize) -> u64 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()).into()
}

fn read_at<const N: usize>(
    input: &mut (impl Read + Seek),
    offset: u64,
) -> Result<[u8; N], ReportError> {
    input.seek(SeekFrom::Start(offset)).map_err(|_| Io)?;
    let mut buffer = [0; N];
    input.read_exact(&mut buffer).map_err(|_| Archive)?;
    Ok(buffer)
}

// Исходный архив можно передать дальше без переупаковки. В обоих заголовках
// допускаются только известные метки времени, по одной каждого вида.
fn timestamps(input: &mut impl Read, length: u64, central: bool) -> Result<(), ReportError> {
    let mut buffer = [0; (4 + 13) + (4 + 32)];
    let bytes = buffer.get_mut(..length as usize).ok_or(Entries)?;
    input.read_exact(bytes).map_err(|_| Archive)?;
    let mut fields: &[u8] = bytes;
    let (mut unix, mut ntfs) = (false, false);
    while !fields.is_empty() {
        let (header, tail) = fields.split_at_checked(4).ok_or(Archive)?;
        let (data, rest) = tail
            .split_at_checked(short(header, 2) as usize)
            .ok_or(Archive)?;
        match short(header, 0) {
            0x5455 => {
                let flags = *data.first().ok_or(Archive)?;
                // В каталоге хранится только время изменения, даже если локально указаны все три.
                let count = if central { flags & 1 } else { flags }.count_ones() as usize;
                if unix || !(1..=7).contains(&flags) || data.len() != 1 + 4 * count {
                    return Err(Archive);
                }
                unix = true;
            }
            0x000a => {
                // Зарезервированные нули, тег 1, длина 24, три значения FILETIME.
                if ntfs || data.len() != 32 || data[..8] != [0, 0, 0, 0, 1, 0, 24, 0] {
                    return Err(Archive);
                }
                ntfs = true;
            }
            _ => return Err(Entries),
        }
        fields = rest;
    }
    Ok(())
}

/// У v1 нет промежутков для других данных. Потоковые писатели могут вынести
/// CRC и размеры после потока в отдельный дескриптор с сигнатурой или без неё.
fn layout(input: &mut (impl Read + Seek), directory: u64, end: u64) -> Result<(), ReportError> {
    let mut next = directory;
    let mut ranges = [(0, 0, None); 2];
    for range in &mut ranges {
        let header = read_at::<46>(input, next)?;
        if &header[..4] != b"PK\x01\x02" || short(&header, 34) != 0 {
            return Err(Archive);
        }
        if short(&header, 32) != 0 {
            return Err(Entries);
        }
        let length = short(&header, 28);
        let name = match length {
            11 => REPORT,
            14 => SAMPLES,
            _ => return Err(Entries),
        };
        let mut bytes = [0; 14];
        let raw = &mut bytes[..length as usize];
        input.read_exact(raw).map_err(|_| Archive)?;
        if raw != name.as_bytes() {
            return Err(Entries);
        }
        let extra = short(&header, 30);
        timestamps(input, extra, true)?;
        next += 46 + length + extra;
        let start = long(&header, 42);
        let local = read_at::<30>(input, start)?;
        if short(&local, 26) != length {
            return Err(Archive);
        }
        input.read_exact(raw).map_err(|_| Archive)?;
        if raw != name.as_bytes() {
            return Err(Archive);
        }
        let extra = short(&local, 28);
        timestamps(input, extra, false)?;
        let data = start + 30 + length + extra;
        let descriptor =
            (short(&header, 8) & 8 != 0).then(|| <[u8; 12]>::try_from(&header[16..28]).unwrap());
        *range = (start, data + long(&header, 20), descriptor);
    }
    if next != end {
        return Err(Entries);
    }
    ranges.sort_unstable_by_key(|r| r.0);
    if ranges[0].0 != 0 {
        return Err(Archive);
    }
    for ((_, data_end, descriptor), boundary) in ranges.into_iter().zip([ranges[1].0, directory]) {
        let gap = boundary.checked_sub(data_end).ok_or(Archive)?;
        match (descriptor, gap) {
            (None, 0) => {}
            (Some(expected), 12 | 16) => {
                if gap == 16 && &read_at::<4>(input, data_end)? != b"PK\x07\x08" {
                    return Err(Archive);
                }
                if read_at::<12>(input, boundary - 12)? != expected {
                    return Err(Integrity);
                }
            }
            _ => return Err(Archive),
        }
    }
    Ok(())
}

// Для отчёта достаточно обычного ZIP32. Сверяем границы и число записей до того,
// как библиотека выделит память под каталог, а затем проверяем и локальные заголовки.
fn open<R: Read + Seek>(mut input: R) -> Result<ZipArchive<R>, ReportError> {
    let size = input.seek(SeekFrom::End(0)).map_err(|_| Io)?;
    if size > MAX_ARCHIVE_BYTES as u64 {
        return Err(Limit("archive"));
    }
    let position = size.checked_sub(22).ok_or(Archive)?;
    let end = read_at::<22>(&mut input, position)?;
    if &end[..8] != b"PK\x05\x06\0\0\0\0" || end[20..] != [0, 0] {
        return Err(Archive);
    }
    if end[8..12] != [2, 0, 2, 0] {
        return Err(Entries);
    }
    let directory = long(&end, 16);
    if directory + long(&end, 12) != position {
        return Err(Archive);
    }
    layout(&mut input, directory, position)?;

    let mut zip = ZipArchive::new(input).map_err(|_| Archive)?;
    if zip.offset() != 0 || zip.central_directory_start() != directory {
        return Err(Archive);
    }
    if zip.len() != 2 || zip.has_duplicate_names() {
        return Err(Entries);
    }
    for i in 0..2 {
        let file = zip.by_index_data(i).map_err(|_| Archive)?;
        let name = match file.name_raw() {
            b"report.json" => REPORT,
            b"samples.ndjson" => SAMPLES,
            _ => return Err(Entries),
        };
        let attributes = file.external_attributes();
        if !file.is_file()
            || !matches!(attributes >> 28, 0 | 8)
            || attributes & 0x410 != 0
            || file.name().map_err(|_| Entries)? != name
        {
            return Err(Entries);
        }
        if file.encrypted()
            || file.flags().as_u16() & !0x80e != 0
            || !matches!(
                file.compression(),
                CompressionMethod::Stored | CompressionMethod::Deflated
            )
        {
            return Err(Unsupported);
        }
        let max = if name == REPORT {
            MAX_REPORT_BYTES
        } else {
            MAX_SAMPLES_BYTES
        };
        if file.size() > max as u64 {
            return Err(Limit(name));
        }
    }
    zip.validate_header_consistency().map_err(|_| Archive)?;
    Ok(zip)
}

// Высокоуровневый читатель ZIP проверяет CRC, но допускает хвост за последним блоком
// Deflate. Сверяем также точное число потреблённых байтов сжатого потока.
fn read_part<R: Read + Seek, T>(
    zip: &mut ZipArchive<R>,
    name: &str,
    read: impl FnOnce(&mut dyn Read, u64) -> Result<T, ReportError>,
) -> Result<T, ReportError> {
    let index = zip.index_for_name(name).ok_or(Entries)?;
    let metadata = zip.by_index_data(index).map_err(|_| Archive)?;
    let (size, compressed, crc) = (
        metadata.size(),
        metadata.compressed_size(),
        metadata.crc32(),
    );
    if metadata.compression() == CompressionMethod::Stored {
        if size != compressed {
            return Err(Integrity);
        }
        return read(&mut zip.by_index(index).map_err(|_| Archive)?, size);
    }
    let raw = zip.by_index_raw(index).map_err(|_| Archive)?;
    let mut stream = DeflateDecoder::new(raw);
    let mut checked = CrcReader::new((&mut stream).take(size + 1));
    let result = read(&mut checked, size)?;
    if u64::from(checked.crc().amount()) != size
        || checked.crc().sum() != crc
        || stream.total_in() != compressed
    {
        return Err(Integrity);
    }
    Ok(result)
}

pub fn decode(input: impl Read + Seek) -> Result<Report, ReportError> {
    let mut zip = open(input)?;
    let bytes = read_part(&mut zip, REPORT, |stream, size| {
        let mut bytes = vec![];
        stream
            .take(MAX_REPORT_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| Integrity)?;
        if bytes.len() as u64 != size {
            return Err(Integrity);
        }
        Ok(bytes)
    })?;
    let mut report = parse_report(&bytes)?;
    drop(bytes);
    read_part(&mut zip, SAMPLES, |stream, size| {
        read_samples(stream, size, &mut report)
    })?;
    validate::content(&report)?;
    Ok(report)
}

pub(super) fn parse_report(bytes: &[u8]) -> Result<Report, ReportError> {
    if bytes.len() > MAX_REPORT_BYTES {
        return Err(Limit(REPORT));
    }
    // В будущих версиях могут появиться неизвестные секции до номера версии.
    #[derive(serde::Deserialize)]
    struct Version {
        format_version: u64,
    }
    if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{')
        && let Ok(version) = serde_json::from_slice::<Version>(bytes)
        && version.format_version != crate::FORMAT_VERSION as u64
    {
        return Err(UnknownVersion(version.format_version));
    }
    json::parse(bytes, REPORT)
}

pub(super) fn read_samples(
    input: impl Read,
    expected: u64,
    report: &mut Report,
) -> Result<(), ReportError> {
    let mut reader = BufReader::new(input.take(MAX_SAMPLES_BYTES as u64 + 1));
    let mut line = Vec::new();
    let mut total = 0;
    loop {
        line.clear();
        let size = reader
            .by_ref()
            .take(MAX_LINE_BYTES as u64 + 2)
            .read_until(b'\n', &mut line)
            .map_err(|_| Integrity)?;
        if size == 0 {
            break;
        }
        total += size;
        if total as u64 > expected {
            return Err(Integrity);
        }
        if total > MAX_SAMPLES_BYTES {
            return Err(Limit(SAMPLES));
        }
        if line.last() == Some(&b'\n') {
            line.pop();
        }
        if line.len() > MAX_LINE_BYTES {
            return Err(Limit("samples.line"));
        }
        if report.samples.len() >= MAX_SAMPLE_ROWS {
            return Err(Limit("samples.rows"));
        }
        if line.contains(&b'\r') {
            return Err(Json(SAMPLES));
        }
        let row: Sample = json::parse(&line, SAMPLES)?;
        if row.values.len() != report.channels.len() {
            return Err(Invalid("samples.values"));
        }
        report.samples.push(row);
    }
    if total as u64 != expected {
        return Err(Integrity);
    }
    Ok(())
}
