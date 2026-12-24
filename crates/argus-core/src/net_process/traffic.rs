//! Byte counts of one process, and which events stay on this computer.
//!
//! No network adapter carries loopback traffic: the adapters' own rates and
//! Windows Task Manager leave it out, and both of its ends are local
//! processes, so counting it as network use shows every byte twice. It is
//! counted apart instead.

/// Bytes, or bytes per second, of one process.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetworkBytes {
    /// To and from other computers.
    pub sent: u64,
    pub received: u64,
    /// Between programs on this computer.
    pub loopback_sent: u64,
    pub loopback_received: u64,
}

impl NetworkBytes {
    fn zip(self, other: Self, f: impl Fn(u64, u64) -> Option<u64>) -> Option<Self> {
        Some(Self {
            sent: f(self.sent, other.sent)?,
            received: f(self.received, other.received)?,
            loopback_sent: f(self.loopback_sent, other.loopback_sent)?,
            loopback_received: f(self.loopback_received, other.loopback_received)?,
        })
    }

    pub fn checked_add(self, other: Self) -> Option<Self> {
        self.zip(other, u64::checked_add)
    }

    pub fn checked_sub(self, other: Self) -> Option<Self> {
        self.zip(other, u64::checked_sub)
    }

    pub(super) fn merge(&mut self, other: Self) {
        self.sent = self.sent.saturating_add(other.sent);
        self.received = self.received.saturating_add(other.received);
        self.loopback_sent = self.loopback_sent.saturating_add(other.loopback_sent);
        self.loopback_received = self
            .loopback_received
            .saturating_add(other.loopback_received);
    }

    pub(super) fn count(&mut self, sent: bool, loopback: bool, bytes: u64) {
        let counter = match (sent, loopback) {
            (true, false) => &mut self.sent,
            (false, false) => &mut self.received,
            (true, true) => &mut self.loopback_sent,
            (false, true) => &mut self.loopback_received,
        };
        *counter = counter.saturating_add(bytes);
    }

    /// These bytes as bytes per second over `elapsed_us` microseconds.
    pub fn per_second(self, elapsed_us: u128) -> Self {
        let rate = |bytes: u64| {
            (u128::from(bytes) * 1_000_000 / elapsed_us.max(1)).min(u64::MAX as u128) as u64
        };
        Self {
            sent: rate(self.sent),
            received: rate(self.received),
            loopback_sent: rate(self.loopback_sent),
            loopback_received: rate(self.loopback_received),
        }
    }
}

/// The addresses follow the process ID and the size in every data event:
/// destination, then source, in network byte order.
const ADDRESSES: usize = 8;

/// Whether an event's payload is traffic between programs on this computer:
/// either end is a loopback address, or both are the same one, which is how
/// Windows reports connections to this computer's own addresses. Without
/// readable addresses it counts as ordinary traffic.
pub(super) fn is_loopback(payload: &[u8], v6: bool) -> bool {
    if v6 {
        ends::<16>(payload)
            .is_some_and(|(a, b)| loopback_v6(a) || loopback_v6(b) || (a == b && a != &[0; 16]))
    } else {
        ends::<4>(payload)
            .is_some_and(|(a, b)| a[0] == 127 || b[0] == 127 || (a == b && a != &[0; 4]))
    }
}

fn ends<const N: usize>(payload: &[u8]) -> Option<(&[u8; N], &[u8; N])> {
    let (destination, rest) = payload.get(ADDRESSES..)?.split_first_chunk::<N>()?;
    Some((destination, rest.first_chunk::<N>()?))
}

/// `::1`, or an IPv4 loopback address in an IPv6 socket (`::ffff:127.0.0.1`).
fn loopback_v6(address: &[u8; 16]) -> bool {
    let address = std::net::Ipv6Addr::from(*address);
    address.is_loopback() || address.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::IpAddr;

    fn payload(destination: &str, source: &str) -> (Vec<u8>, bool) {
        let mut data = [42u32.to_le_bytes(), 512u32.to_le_bytes()].concat();
        let mut v6 = false;
        for address in [destination, source] {
            match address.parse().unwrap() {
                IpAddr::V4(ip) => data.extend(ip.octets()),
                IpAddr::V6(ip) => {
                    v6 = true;
                    data.extend(ip.octets());
                }
            }
        }
        (data, v6)
    }

    #[test]
    fn traffic_that_stays_on_this_computer_is_told_apart() {
        for (destination, source, expected) in [
            ("127.0.0.1", "127.0.0.1", true),
            ("127.0.0.2", "127.0.0.1", true),
            ("127.0.0.1", "192.0.2.10", true),
            // This computer's own address on a network.
            ("192.0.2.10", "192.0.2.10", true),
            ("192.0.2.1", "192.0.2.10", false),
            ("198.51.100.7", "192.0.2.10", false),
            ("239.255.255.250", "192.0.2.10", false),
            ("255.255.255.255", "0.0.0.0", false),
            // Addresses the event does not tell are not a match.
            ("0.0.0.0", "0.0.0.0", false),
            ("::1", "::1", true),
            ("2001:db8::10", "2001:db8::10", true),
            ("::ffff:127.0.0.1", "::ffff:127.0.0.1", true),
            ("2001:db8::1", "2001:db8::10", false),
            ("ff02::fb", "fe80::10", false),
            ("::", "::", false),
        ] {
            let (data, v6) = payload(destination, source);
            assert_eq!(
                is_loopback(&data, v6),
                expected,
                "{source} to {destination}"
            );
        }
    }

    #[test]
    fn events_too_short_for_their_addresses_are_ordinary_traffic() {
        for (destination, source) in [("127.0.0.1", "127.0.0.1"), ("::1", "::1")] {
            let (data, v6) = payload(destination, source);
            assert!(is_loopback(&data, v6));
            for end in 0..data.len() {
                assert!(!is_loopback(&data[..end], v6), "{end} bytes");
            }
        }
    }

    #[test]
    fn arithmetic_covers_every_counter() {
        let a = NetworkBytes {
            sent: 1,
            received: 2,
            loopback_sent: 3,
            loopback_received: 4,
        };
        let sum = a.checked_add(a).unwrap();
        assert_eq!(sum.checked_sub(a), Some(a));
        assert_eq!(a.checked_sub(sum), None);
        assert_eq!(a.per_second(500_000), sum);
        let mut merged = a;
        merged.merge(a);
        assert_eq!(merged, sum);
        let mut counted = NetworkBytes::default();
        counted.count(true, false, 1);
        counted.count(false, false, 2);
        counted.count(true, true, 3);
        counted.count(false, true, 4);
        assert_eq!(counted, a);
        let full = NetworkBytes {
            loopback_received: u64::MAX,
            ..a
        };
        assert_eq!(full.checked_add(a), None);
        assert_eq!(full.per_second(1).loopback_received, u64::MAX);
    }
}
