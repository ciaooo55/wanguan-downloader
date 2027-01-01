//! Cast wire.

pub fn encode_cast_message(namespace: &str, destination: &str, payload: &str) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend(proto_varint_field(1, 0));
    body.extend(proto_string_field(2, "sender-0"));
    body.extend(proto_string_field(3, destination));
    body.extend(proto_string_field(4, namespace));
    body.extend(proto_varint_field(5, 0));
    body.extend(proto_string_field(6, payload));
    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
    frame.extend(body);
    frame
}

pub fn decode_cast_payload(frame: &[u8]) -> Option<(String, String)> {
    if frame.len() < 4 {
        return None;
    }
    let len = u32::from_be_bytes(frame[0..4].try_into().ok()?) as usize;
    let body = frame.get(4..4usize.checked_add(len)?)?;
    let mut at = 0;
    let mut namespace = String::new();
    let mut payload = String::new();
    while at < body.len() {
        let (tag, next) = proto_read_varint(body, at)?;
        at = next;
        let field = (tag >> 3) as u32;
        let wire = tag & 7;
        if wire == 0 {
            let (_, next) = proto_read_varint(body, at)?;
            at = next;
        } else if wire == 1 {
            at = at.checked_add(8).filter(|&end| end <= body.len())?;
        } else if wire == 2 {
            let (nlen, next) = proto_read_varint(body, at)?;
            at = next;
            // `nlen` is a network-supplied varint. Without a checked add a length
            // near usize::MAX wraps in release builds and survives only because
            // `body.get(..)` then returns None; an overflow-checked build panics on
            // the add instead. Fail closed instead of relying on the wrap.
            let end = at.checked_add(nlen as usize)?;
            let bytes = body.get(at..end)?;
            if field == 4 {
                namespace = std::str::from_utf8(bytes).ok()?.to_string();
            } else if field == 6 {
                payload = std::str::from_utf8(bytes).ok()?.to_string();
            }
            at = end;
        } else if wire == 5 {
            at = at.checked_add(4).filter(|&end| end <= body.len())?;
        } else {
            return None;
        }
    }
    Some((namespace, payload))
}

pub(super) fn proto_string_field(field: u32, value: &str) -> Vec<u8> {
    let mut out = proto_varint(((field as u64) << 3) | 2);
    let bytes = value.as_bytes();
    out.extend(proto_varint(bytes.len() as u64));
    out.extend_from_slice(bytes);
    out
}

pub(super) fn proto_varint_field(field: u32, value: u64) -> Vec<u8> {
    let mut out = proto_varint((field as u64) << 3);
    out.extend(proto_varint(value));
    out
}

pub(super) fn proto_varint(mut value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let mut byte = (value & 0x7F) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            break;
        }
    }
    out
}

pub(super) fn proto_read_varint(buf: &[u8], mut at: usize) -> Option<(u64, usize)> {
    let mut value = 0u64;
    let mut shift = 0;
    loop {
        let byte = *buf.get(at)?;
        at += 1;
        if shift == 63 && byte > 1 {
            return None;
        }
        value |= u64::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            return Some((value, at));
        }
        shift += 7;
        if shift > 63 {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_cast_payload_skips_binary_payload_and_fixed_width_fields() {
        let mut body = Vec::new();
        body.extend(proto_varint_field(1, 0));
        body.extend(proto_string_field(
            4,
            "urn:x-cast:com.google.cast.tp.deviceauth",
        ));
        // Field 7: payload_binary with arbitrary non-UTF-8 bytes (wire type 2)
        let binary = [0xff_u8, 0xfe, 0x00, 0x80, 0xde, 0xad];
        body.extend(proto_varint((7u64 << 3) | 2));
        body.extend(proto_varint(binary.len() as u64));
        body.extend_from_slice(&binary);
        // Unknown fixed32 (wire 5) and fixed64 (wire 1) fields
        body.extend(proto_varint((12u64 << 3) | 5));
        body.extend_from_slice(&[1, 2, 3, 4]);
        body.extend(proto_varint((13u64 << 3) | 1));
        body.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);

        let mut frame = (body.len() as u32).to_be_bytes().to_vec();
        frame.extend(body);

        let (ns, payload) = decode_cast_payload(&frame).expect("binary CastV2 frame must decode");
        assert_eq!(ns, "urn:x-cast:com.google.cast.tp.deviceauth");
        assert!(payload.is_empty());
    }
}
