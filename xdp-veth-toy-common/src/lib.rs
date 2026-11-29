#![no_std]

#[cfg(any(feature = "user", test))]
extern crate std;

pub const COUNTER_UDP_TOTAL: u32 = 0;
pub const COUNTER_UDP_PORT_9000: u32 = 1;
pub const COUNTER_DROPPED_9999: u32 = 2;
pub const COUNTER_NOT_UDP: u32 = 3;
pub const COUNTER_MALFORMED: u32 = 4;
pub const NUM_COUNTERS: u32 = 5;

pub const ACTION_ABORTED: u32 = 0;
pub const ACTION_DROP: u32 = 1;
pub const ACTION_PASS: u32 = 2;

pub const PORT_SINK: u16 = 9000;
pub const PORT_DROP: u16 = 9999;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decision {
    pub primary_counter: u32,
    pub secondary_counter: Option<u32>,
    pub action: u32,
}

pub fn decide_packet(is_ipv4: bool, is_udp: bool, dst_port: Option<u16>) -> Decision {
    if !is_ipv4 || !is_udp {
        return Decision {
            primary_counter: COUNTER_NOT_UDP,
            secondary_counter: None,
            action: ACTION_PASS,
        };
    }

    match dst_port {
        Some(PORT_DROP) => Decision {
            primary_counter: COUNTER_UDP_TOTAL,
            secondary_counter: Some(COUNTER_DROPPED_9999),
            action: ACTION_DROP,
        },
        Some(PORT_SINK) => Decision {
            primary_counter: COUNTER_UDP_TOTAL,
            secondary_counter: Some(COUNTER_UDP_PORT_9000),
            action: ACTION_PASS,
        },
        Some(_) => Decision {
            primary_counter: COUNTER_UDP_TOTAL,
            secondary_counter: None,
            action: ACTION_PASS,
        },
        None => Decision {
            primary_counter: COUNTER_MALFORMED,
            secondary_counter: None,
            action: ACTION_PASS,
        },
    }
}

#[cfg(any(feature = "user", test))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub udp_total: u64,
    pub udp_9000: u64,
    pub dropped_9999: u64,
    pub not_udp: u64,
    pub malformed: u64,
}

#[cfg(any(feature = "user", test))]
impl Stats {
    pub fn format_line(&self) -> std::string::String {
        std::format!(
            "STATS udp_total={} udp_9000={} dropped_9999={} not_udp={} malformed={}",
            self.udp_total,
            self.udp_9000,
            self.dropped_9999,
            self.not_udp,
            self.malformed
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_non_ipv4_passes_and_counts_not_udp() {
        let dec = decide_packet(false, false, None);
        assert_eq!(dec.action, ACTION_PASS);
        assert_eq!(dec.primary_counter, COUNTER_NOT_UDP);
        assert_eq!(dec.secondary_counter, None);
    }

    #[test]
    fn test_ipv4_icmp_passes_and_counts_not_udp() {
        let dec = decide_packet(true, false, None);
        assert_eq!(dec.action, ACTION_PASS);
        assert_eq!(dec.primary_counter, COUNTER_NOT_UDP);
        assert_eq!(dec.secondary_counter, None);
    }

    #[test]
    fn test_udp_port_9000_passes_and_counts_both() {
        let dec = decide_packet(true, true, Some(PORT_SINK));
        assert_eq!(dec.action, ACTION_PASS);
        assert_eq!(dec.primary_counter, COUNTER_UDP_TOTAL);
        assert_eq!(dec.secondary_counter, Some(COUNTER_UDP_PORT_9000));
    }

    #[test]
    fn test_udp_port_9999_drops_and_counts_both() {
        let dec = decide_packet(true, true, Some(PORT_DROP));
        assert_eq!(dec.action, ACTION_DROP);
        assert_eq!(dec.primary_counter, COUNTER_UDP_TOTAL);
        assert_eq!(dec.secondary_counter, Some(COUNTER_DROPPED_9999));
    }

    #[test]
    fn test_udp_other_port_passes_and_counts_total_only() {
        let dec = decide_packet(true, true, Some(53));
        assert_eq!(dec.action, ACTION_PASS);
        assert_eq!(dec.primary_counter, COUNTER_UDP_TOTAL);
        assert_eq!(dec.secondary_counter, None);
    }

    #[test]
    fn test_udp_malformed_passes_and_counts_malformed() {
        let dec = decide_packet(true, true, None);
        assert_eq!(dec.action, ACTION_PASS);
        assert_eq!(dec.primary_counter, COUNTER_MALFORMED);
        assert_eq!(dec.secondary_counter, None);
    }

    #[test]
    fn test_stats_formatting() {
        let stats = Stats {
            udp_total: 8,
            udp_9000: 5,
            dropped_9999: 3,
            not_udp: 2,
            malformed: 0,
        };
        assert_eq!(
            stats.format_line(),
            "STATS udp_total=8 udp_9000=5 dropped_9999=3 not_udp=2 malformed=0"
        );
    }
}
