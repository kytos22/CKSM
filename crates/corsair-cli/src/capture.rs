use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{fs::File, path::Path};

const MAX_EXPORT_BYTES: u64 = 64 * 1024 * 1024;
const MAX_PAYLOAD_BYTES: usize = 4096;
const MAX_DETAILS: usize = 200;

#[derive(Deserialize)]
struct Row {
    #[serde(rename = "frame.number")]
    frame: u64,
    #[serde(rename = "usb.endpoint_address")]
    endpoint: String,
    #[serde(rename = "usb.capdata", default)]
    cap_data: String,
    #[serde(rename = "usbhid.data", default)]
    hid_data: String,
    #[serde(rename = "data.data", default)]
    raw_data: String,
}

struct Packet {
    frame: u64,
    endpoint: u8,
    payload: Vec<u8>,
}

#[derive(Debug, Serialize)]
pub struct Comparison {
    before_packets: usize,
    after_packets: usize,
    unchanged: usize,
    changed: usize,
    only_before: usize,
    only_after: usize,
    details_omitted: usize,
    details: Vec<Difference>,
}

#[derive(Debug, Serialize)]
struct Difference {
    before_frame: Option<u64>,
    after_frame: Option<u64>,
    before_bytes: Option<usize>,
    after_bytes: Option<usize>,
    kind: &'static str,
    offsets: Vec<ByteDifference>,
}

#[derive(Debug, Serialize)]
struct ByteDifference {
    offset: usize,
    before: Option<u8>,
    after: Option<u8>,
}

fn endpoint(value: &str) -> Result<u8> {
    let value = value.trim();
    let number = match value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        Some(hex) => u8::from_str_radix(hex, 16)?,
        None => value.parse()?,
    };
    ensure!(number & 0x70 == 0, "dirección de endpoint inválida");
    Ok(number)
}

fn payload(value: &str) -> Result<Vec<u8>> {
    let digits: Vec<_> = value
        .bytes()
        .filter(|&byte| byte != b':' && !byte.is_ascii_whitespace())
        .collect();
    ensure!(
        digits.len() <= MAX_PAYLOAD_BYTES * 2 && digits.len().is_multiple_of(2),
        "longitud hexadecimal inválida"
    );
    digits
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let text = std::str::from_utf8(pair)?;
            ensure!(
                pair.iter().all(u8::is_ascii_hexdigit),
                "byte hexadecimal inválido"
            );
            Ok(u8::from_str_radix(text, 16)?)
        })
        .collect()
}

fn read(path: &Path, selected_endpoint: Option<u8>) -> Result<Vec<Packet>> {
    let file = File::open(path).with_context(|| format!("abriendo {}", path.display()))?;
    ensure!(
        file.metadata()?.len() <= MAX_EXPORT_BYTES,
        "exportación TSV mayor que 64 MiB"
    );
    let mut csv = csv::ReaderBuilder::new().delimiter(b'\t').from_reader(file);
    let headers = csv.headers()?;
    ensure!(
        headers
            .iter()
            .any(|header| matches!(header, "usb.capdata" | "usbhid.data" | "data.data")),
        "falta la columna usb.capdata, usbhid.data o data.data"
    );
    let mut packets = Vec::new();
    for row in csv.deserialize::<Row>() {
        let row = row.with_context(|| format!("leyendo {}", path.display()))?;
        let Some(value) = [&row.cap_data, &row.hid_data, &row.raw_data]
            .into_iter()
            .find(|value| !value.trim().is_empty())
        else {
            continue;
        };
        let address =
            endpoint(&row.endpoint).with_context(|| format!("endpoint en trama {}", row.frame))?;
        if selected_endpoint.is_some_and(|selected| selected != address) {
            continue;
        }
        let payload = payload(value).with_context(|| format!("payload en trama {}", row.frame))?;
        packets.push(Packet {
            frame: row.frame,
            endpoint: address,
            payload,
        });
    }
    Ok(packets)
}

pub fn compare(before: &Path, after: &Path, selected_endpoint: Option<&str>) -> Result<Comparison> {
    let selected_endpoint = selected_endpoint.map(endpoint).transpose()?;
    let before = read(before, selected_endpoint)?;
    let after = read(after, selected_endpoint)?;
    compare_packets(&before, &after)
}

fn compare_packets(before: &[Packet], after: &[Packet]) -> Result<Comparison> {
    let Some(first) = before.first().or_else(|| after.first()) else {
        bail!("ninguna exportación contiene payloads para el endpoint solicitado");
    };
    ensure!(
        before
            .iter()
            .chain(after)
            .all(|packet| packet.endpoint == first.endpoint),
        "las exportaciones mezclan endpoints; filtra mediante --endpoint"
    );
    let mut result = Comparison {
        before_packets: before.len(),
        after_packets: after.len(),
        unchanged: 0,
        changed: 0,
        only_before: 0,
        only_after: 0,
        details_omitted: 0,
        details: Vec::new(),
    };
    let (mut left, mut right) = (0, 0);
    while left < before.len() || right < after.len() {
        match (before.get(left), after.get(right)) {
            (Some(a), Some(b)) if a.payload == b.payload => {
                result.unchanged += 1;
                left += 1;
                right += 1;
            }
            (Some(a), Some(b)) => {
                let inserted = after
                    .get(right + 1)
                    .is_some_and(|next| a.payload == next.payload);
                let removed = before
                    .get(left + 1)
                    .is_some_and(|next| next.payload == b.payload);
                if inserted && !removed {
                    result.record(None, Some(b));
                    right += 1;
                } else if removed && !inserted {
                    result.record(Some(a), None);
                    left += 1;
                } else {
                    result.record(Some(a), Some(b));
                    left += 1;
                    right += 1;
                }
            }
            (Some(a), None) => {
                result.record(Some(a), None);
                left += 1;
            }
            (None, Some(b)) => {
                result.record(None, Some(b));
                right += 1;
            }
            (None, None) => break,
        }
    }
    Ok(result)
}

impl Comparison {
    fn record(&mut self, a: Option<&Packet>, b: Option<&Packet>) {
        let (kind, counter) = match (a, b) {
            (Some(_), Some(_)) => ("changed", &mut self.changed),
            (Some(_), None) => ("only_before", &mut self.only_before),
            (None, Some(_)) => ("only_after", &mut self.only_after),
            (None, None) => return,
        };
        *counter += 1;
        if self.details.len() >= MAX_DETAILS {
            self.details_omitted += 1;
            return;
        }
        let before = a.map_or(&[][..], |packet| packet.payload.as_slice());
        let after = b.map_or(&[][..], |packet| packet.payload.as_slice());
        let offsets = (0..before.len().max(after.len()))
            .filter_map(|offset| {
                let before = before.get(offset).copied();
                let after = after.get(offset).copied();
                (before != after).then_some(ByteDifference {
                    offset,
                    before,
                    after,
                })
            })
            .collect();
        self.details.push(Difference {
            before_frame: a.map(|packet| packet.frame),
            after_frame: b.map(|packet| packet.frame),
            before_bytes: a.map(|packet| packet.payload.len()),
            after_bytes: b.map(|packet| packet.payload.len()),
            kind,
            offsets,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(frame: u64, payload: &[u8]) -> Packet {
        Packet {
            frame,
            endpoint: 0x81,
            payload: payload.to_vec(),
        }
    }

    #[test]
    fn aligns_a_single_insertion_and_reports_a_value_change() {
        let a = [packet(1, &[0, 1]), packet(2, &[0, 2]), packet(3, &[0, 3])];
        let b = [
            packet(4, &[0, 1]),
            packet(5, &[4, 5]),
            packet(6, &[0, 2]),
            packet(7, &[0, 4]),
        ];
        let result = compare_packets(&a, &b).unwrap();
        assert_eq!(
            (result.unchanged, result.changed, result.only_after),
            (2, 1, 1)
        );
        let changed = &result.details[1];
        assert_eq!(
            (changed.before_frame, changed.after_frame),
            (Some(3), Some(7))
        );
        assert_eq!(
            (
                changed.offsets[0].offset,
                changed.offsets[0].before,
                changed.offsets[0].after
            ),
            (1, Some(3), Some(4))
        );
    }

    #[test]
    fn rejects_invalid_fields() {
        assert_eq!(payload("00:08 ff").unwrap(), [0, 8, 255]);
        assert!(payload("0x").is_err());
        assert!(payload("f").is_err());
        assert_eq!(endpoint("0x81").unwrap(), 129);
        assert!(endpoint("0xff").is_err());
    }
}
