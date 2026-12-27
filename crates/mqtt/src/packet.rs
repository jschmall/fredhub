//! The packets of MQTT 3.1.1 that a client needs which only publishes with QoS 0.
//! <https://docs.oasis-open.org/mqtt/mqtt/v3.1.1/mqtt-v3.1.1.html>

pub const PING: [u8; 2] = [0xc0, 0];
pub const PING_ANSWER: [u8; 2] = [0xd0, 0];
pub const DISCONNECT: [u8; 2] = [0xe0, 0];

/// First byte, length of the rest (7 bits a byte, the lowest first), the rest.
fn packet(first: u8, body: &[u8]) -> Vec<u8> {
    let mut p = Vec::with_capacity(body.len() + 5);
    p.push(first);
    let mut n = body.len();
    loop {
        let b = (n % 128) as u8;
        n /= 128;
        p.push(if n > 0 { b | 0x80 } else { b });
        if n == 0 {
            break;
        }
    }
    p.extend_from_slice(body);
    p
}

/// Text or bytes with their length in 2 bytes.
fn field(to: &mut Vec<u8>, s: &str) {
    debug_assert!(s.len() <= 65_535);
    to.extend_from_slice(&(s.len() as u16).to_be_bytes());
    to.extend_from_slice(s.as_bytes());
}

pub fn connect(
    id: &str,
    user: &str,
    password: &str,
    will: Option<(&str, &str)>,
    keep_alive_s: u16,
) -> Vec<u8> {
    let mut b = Vec::new();
    field(&mut b, "MQTT");
    b.push(4); // 3.1.1
    let mut flags = 0x02; // clean session
    if will.is_some() {
        flags |= 0x04 | 0x20; // with a will, retained
    }
    if !user.is_empty() {
        flags |= 0x80;
        if !password.is_empty() {
            flags |= 0x40;
        }
    }
    b.push(flags);
    b.extend_from_slice(&keep_alive_s.to_be_bytes());
    field(&mut b, id);
    if let Some((topic, message)) = will {
        field(&mut b, topic);
        field(&mut b, message);
    }
    if !user.is_empty() {
        field(&mut b, user);
        if !password.is_empty() {
            field(&mut b, password);
        }
    }
    packet(0x10, &b)
}

/// The answer to `connect`.
pub fn connected(answer: [u8; 4]) -> Result<(), &'static str> {
    match answer {
        [0x20, 2, _, 0] => Ok(()),
        [0x20, 2, _, 1] => Err("the broker does not know MQTT 3.1.1"),
        [0x20, 2, _, 2] => Err("the broker refused the client ID"),
        [0x20, 2, _, 3] => Err("the broker is not available"),
        [0x20, 2, _, 4] => Err("wrong user name or password"),
        [0x20, 2, _, 5] => {
            Err("the broker refused the connection: check the user name and password")
        }
        [0x20, 2, _, _] => Err("the broker refused the connection"),
        _ => Err("an answer that is not MQTT"),
    }
}

pub fn publish(topic: &str, message: &str, retain: bool) -> Vec<u8> {
    let mut b = Vec::with_capacity(topic.len() + message.len() + 2);
    field(&mut b, topic);
    b.extend_from_slice(message.as_bytes());
    packet(0x30 | u8::from(retain), &b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_as_in_the_standard() {
        assert_eq!(
            publish("a/b", "hi", false),
            [0x30, 7, 0, 3, b'a', b'/', b'b', b'h', b'i']
        );
        assert_eq!(publish("a", "", true), [0x31, 3, 0, 1, b'a']);
        // lengths of the standard, table 2.4
        for (n, len) in [
            (127, vec![0x7f]),
            (128, vec![0x80, 1]),
            (16_383, vec![0xff, 0x7f]),
            (16_384, vec![0x80, 0x80, 1]),
        ] {
            let p = packet(0x30, &vec![0; n]);
            assert_eq!(p[1..=len.len()], len, "{n}");
            assert_eq!(p.len(), 1 + len.len() + n);
        }
        let c = connect("id", "", "", None, 30);
        assert_eq!(
            c,
            [0x10, 14, 0, 4, b'M', b'Q', b'T', b'T', 4, 2, 0, 30, 0, 2, b'i', b'd']
        );
        let c = connect("id", "u", "p", Some(("w", "x")), 30);
        assert_eq!(c[9], 0x80 | 0x40 | 0x20 | 0x04 | 0x02);
        assert_eq!(c[16..], *b"\0\x01w\0\x01x\0\x01u\0\x01p");
    }

    #[test]
    fn answers_of_the_broker() {
        assert!(connected([0x20, 2, 0, 0]).is_ok());
        assert!(connected([0x20, 2, 0, 5]).unwrap_err().contains("password"));
        assert!(connected(*b"HTTP").unwrap_err().contains("not MQTT"));
    }
}
