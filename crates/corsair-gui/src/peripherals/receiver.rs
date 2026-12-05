use super::Reading;
use corsair_hid::{Interface, Native, UsbSerial, inspect};
use std::time::Duration;

const DEVICE: (u16, u16) = (0x046d, 0xc54d);
const SHORT_COLLECTION: (u16, u16) = (0xff00, 0x0001);
const REPORT_LEN: usize = 7;
const REPORT_ID: u8 = 0x10;
const ADDRESS: u8 = 0xff;
const READ_REGISTER: u8 = 0x81;
const FIRMWARE: u8 = 0xf1;
const CONNECTION: u8 = 0x02;
const TIMEOUT: Duration = Duration::from_millis(330);

pub(super) fn details(interfaces: &[Interface], serial: &UsbSerial) -> Option<Vec<Reading>> {
    let mut candidates = interfaces.iter().filter(|interface| {
        (interface.vid, interface.pid) == DEVICE
            && (interface.usage_page, interface.usage) == SHORT_COLLECTION
            && interface.serial.as_ref() == Some(serial)
    });
    let interface = candidates.next()?;
    if candidates.next().is_some() || !serial.is_valid() {
        return None;
    }
    let caps = inspect(interface).ok()?;
    if (caps.vid, caps.pid) != DEVICE
        || (caps.usage_page, caps.usage) != SHORT_COLLECTION
        || (
            usize::from(caps.input_bytes),
            usize::from(caps.output_bytes),
        ) != (REPORT_LEN, REPORT_LEN)
    {
        return None;
    }
    let mut transport = Native::open_shared(interface, caps).ok()?;
    if transport.serial_number().ok()?.as_ref() != Some(serial) {
        return None;
    }

    // The receiver uses HID++ 1.0 at address FF. The paired mouse uses
    // address 01 and HID++ 2.0 on a separate long-report collection.
    let version = read_register(&mut transport, FIRMWARE, 1)?;
    let mut firmware = version_pair(version);
    if let Some([_, high, low]) = read_register(&mut transport, FIRMWARE, 2) {
        firmware.push_str(&format!(".B{high:02X}{low:02X}"));
    }
    let mut readings = vec![Reading::new(
        "LIGHTSPEED receiver firmware",
        "Firmware del receptor LIGHTSPEED",
        firmware,
    )];
    for (selector, english, spanish) in [
        (
            4,
            "Receiver bootloader",
            "Cargador de arranque del receptor",
        ),
        (
            3,
            "Additional receiver version",
            "Versión adicional del receptor",
        ),
    ] {
        if let Some(version) = read_register(&mut transport, FIRMWARE, selector) {
            readings.push(Reading::new(english, spanish, version_pair(version)));
        }
    }
    if let Some([_, count, _]) = read_register(&mut transport, CONNECTION, 0)
        && count <= 6
    {
        readings.push(Reading::new(
            "Devices reported by receiver",
            "Dispositivos que informa el receptor",
            count.to_string(),
        ));
    }
    (transport.serial_number().ok()?.as_ref() == Some(serial)).then_some(readings)
}

fn read_register(transport: &mut Native, register: u8, selector: u8) -> Option<[u8; 3]> {
    let request = [REPORT_ID, ADDRESS, READ_REGISTER, register, selector, 0, 0];
    let mut response = [0; REPORT_LEN];
    transport
        .exchange_matching(&request, &mut response, TIMEOUT, |frame| {
            response_payload(frame, register, selector).is_some()
                || frame.starts_with(&[REPORT_ID, ADDRESS, 0x8f, READ_REGISTER, register])
        })
        .ok()?;
    response_payload(&response, register, selector)
}

fn response_payload(frame: &[u8], register: u8, selector: u8) -> Option<[u8; 3]> {
    let &[
        REPORT_ID,
        ADDRESS,
        READ_REGISTER,
        reply_register,
        marker,
        first,
        second,
    ] = frame
    else {
        return None;
    };
    (reply_register == register && (register != FIRMWARE || marker == selector))
        .then_some([marker, first, second])
}

fn version_pair([_, major, minor]: [u8; 3]) -> String {
    format!("{major:02X}.{minor:02X}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_short_addressed_receiver_replies() {
        let firmware = [0x10, 0xff, 0x81, 0xf1, 1, 7, 2];
        let version = response_payload(&firmware, FIRMWARE, 1).unwrap();
        assert_eq!(version_pair(version), "07.02");
        assert!(response_payload(&firmware, FIRMWARE, 2).is_none());
        let mut mouse = firmware;
        mouse[1] = 1;
        assert!(response_payload(&mouse, FIRMWARE, 1).is_none());
        let connect = [0x10, 0xff, 0x81, 2, 0, 1, 0];
        assert_eq!(response_payload(&connect, CONNECTION, 0), Some([0, 1, 0]));
        assert!(response_payload(&connect[..6], CONNECTION, 0).is_none());
    }
}
