use std::net::IpAddr;

/// IP address utilities for validation and CIDR matching (IPv4 + IPv6).
pub struct IpUtils;

impl IpUtils {
    pub fn ip_to_int(ip: &str) -> Option<u32> {
        if ip.is_empty() {
            return None;
        }
        let ipv4 = if let Some(rest) = ip.strip_prefix("::ffff:") {
            rest
        } else {
            ip
        };
        let addr: std::net::Ipv4Addr = ipv4.parse().ok()?;
        Some(u32::from(addr))
    }

    pub fn is_ip_allowed(client_ip: &str, allowed_ips: &[String]) -> bool {
        if allowed_ips.is_empty() {
            return true;
        }

        let normalized = if client_ip == "::1" {
            "127.0.0.1"
        } else if let Some(rest) = client_ip.strip_prefix("::ffff:") {
            rest
        } else {
            client_ip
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
    fn test_ip_to_int() {
        assert_eq!(IpUtils::ip_to_int("127.0.0.1"), Some(2130706433));
        assert_eq!(IpUtils::ip_to_int("::ffff:127.0.0.1"), Some(2130706433));
        assert_eq!(IpUtils::ip_to_int(""), None);
        assert_eq!(IpUtils::ip_to_int("invalid"), None);
    }

    #[test]
    fn test_is_ip_allowed() {
        assert!(IpUtils::is_ip_allowed("127.0.0.1", &[]));
        assert!(IpUtils::is_ip_allowed(
            "127.0.0.1",
            &["0.0.0.0/0".to_string()]
        ));
        assert!(IpUtils::is_ip_allowed(
            "192.168.1.5",
            &["192.168.1.0/24".to_string()]
        ));
        assert!(!IpUtils::is_ip_allowed(
            "10.0.0.1",
            &["192.168.1.0/24".to_string()]
        ));
    }
}
