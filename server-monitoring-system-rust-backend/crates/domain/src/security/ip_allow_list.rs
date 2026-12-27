use std::net::IpAddr;

/// Network allow-list matcher supporting exact IPv4/IPv6, wildcards, and IPv4 CIDR ranges.
pub struct IpAllowList;

impl IpAllowList {
    pub fn ipv4_to_u32(ip: &str) -> Option<u32> {
        if ip.is_empty() {
            return None;
        }
        let ipv4 = ip.strip_prefix("::ffff:").unwrap_or(ip);
        let addr: std::net::Ipv4Addr = ipv4.parse().ok()?;
        Some(u32::from(addr))
    }

    pub fn is_allowed(client_ip: &str, allowed_ips: &[String]) -> bool {
        if allowed_ips.is_empty() {
            return true;
        }

        let normalized = if client_ip == "::1" {
            "127.0.0.1"
        } else {
            client_ip.strip_prefix("::ffff:").unwrap_or(client_ip)
        };

        let parsed_client: Option<IpAddr> = normalized.parse().ok();

        for allowed in allowed_ips {
            if allowed == "0.0.0.0/0" || allowed == "*" || allowed == normalized {
                return true;
            }

            if let Some((subnet_str, mask_str)) = allowed.split_once('/') {
                if let (Some(IpAddr::V4(client_v4)), Ok(subnet_v4), Ok(mask)) = (
                    parsed_client,
                    subnet_str.parse::<std::net::Ipv4Addr>(),
                    mask_str.parse::<u32>(),
                ) {
                    if mask <= 32 {
                        let network_mask = if mask == 0 {
                            0
                        } else {
                            0xFFFF_FFFFu32 << (32 - mask)
                        };
                        if (u32::from(client_v4) & network_mask)
                            == (u32::from(subnet_v4) & network_mask)
                        {
                            return true;
                        }
                    }
                }
            }
        }

        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipv4_conversion_handles_mapped_v6() {
        assert_eq!(IpAllowList::ipv4_to_u32("127.0.0.1"), Some(2_130_706_433));
        assert_eq!(
            IpAllowList::ipv4_to_u32("::ffff:127.0.0.1"),
            Some(2_130_706_433)
        );
        assert_eq!(IpAllowList::ipv4_to_u32(""), None);
        assert_eq!(IpAllowList::ipv4_to_u32("invalid"), None);
    }

    #[test]
    fn cidr_and_wildcard_matching() {
        assert!(IpAllowList::is_allowed("127.0.0.1", &[]));
        assert!(IpAllowList::is_allowed("127.0.0.1", &["0.0.0.0/0".into()]));
        assert!(IpAllowList::is_allowed(
            "192.168.1.5",
            &["192.168.1.0/24".into()]
        ));
        assert!(!IpAllowList::is_allowed(
            "10.0.0.1",
            &["192.168.1.0/24".into()]
        ));
    }
}
