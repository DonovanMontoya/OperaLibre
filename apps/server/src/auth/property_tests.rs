use super::*;
use crate::unit_tests::property_tests::property_config;
use proptest::prelude::*;
// Named so it wins over the router's `any` from the crate-wide imports.
use proptest::prelude::any;
use proptest::test_runner::Config;
use std::net::{Ipv4Addr, Ipv6Addr};

const NOW: u64 = 1_800_000_000;

fn public_ipv6_network() -> impl Strategy<Value = u64> {
    // Global unicast, 2000::/3.
    any::<u64>().prop_map(|bits| (bits >> 3) | (1 << 61))
}

fn private_ipv6_network() -> impl Strategy<Value = u64> {
    // Unique local (which includes Tailscale) and link-local.
    prop_oneof![
        any::<u64>().prop_map(|bits| (bits >> 8) | (0xfd << 56)),
        Just(0xfe80 << 48),
    ]
}

fn ipv6(network: u64, host: u64) -> IpAddr {
    IpAddr::V6(Ipv6Addr::from(
        (u128::from(network) << 64) | u128::from(host),
    ))
}

/// A few addresses that share networks, so counters collide the way they
/// do on a real home or hosting network.
fn client_address() -> impl Strategy<Value = IpAddr> {
    prop_oneof![
        (1u8..4).prop_map(|host| IpAddr::V4(Ipv4Addr::new(192, 0, 2, host))),
        (0u64..2, 1u64..4).prop_map(|(network, host)| ipv6(0x2001_0db8_0000_0000 + network, host)),
        (1u64..3).prop_map(|host| ipv6(0xfd7a_115c_a1e0_0000, host)),
    ]
}

fn counter() -> impl Strategy<Value = LoginThrottle> {
    (
        prop_oneof![1u32..5, Just(LOGIN_MAX_FAILURES), 25u32..30, 50u32..60],
        0u64..2 * LOGIN_LOCKOUT_SECONDS,
    )
        .prop_map(|(failures, age)| LoginThrottle {
            failures,
            last_failure: NOW - age,
            run: 0,
        })
}

#[derive(Debug, Clone)]
enum Meanwhile {
    FailsAgain,
    ExpiresThenFails,
    EvictedThenFails,
}

proptest! {
    #![proptest_config(property_config())]

    // fb634a81, 8681b352: a public IPv6 host can pick any address in its
    // /64, so the whole /64 shares one address budget; private IPv6
    // addresses and IPv4 addresses are each a device of their own, and an
    // IPv4 client is the same client however the socket spells it.
    #[test]
    fn the_address_budget_follows_the_device(
        public in public_ipv6_network(),
        other_public in public_ipv6_network(),
        private in private_ipv6_network(),
        hosts in any::<(u64, u64)>(),
        v4 in any::<[u8; 4]>(),
        username in "[a-zA-Z0-9]{1,12}",
    ) {
        prop_assume!(hosts.0 != hosts.1 && public != other_public);
        prop_assert_eq!(
            login_ip_throttle_key(ipv6(public, hosts.0)),
            login_ip_throttle_key(ipv6(public, hosts.1))
        );
        prop_assert_ne!(
            login_ip_throttle_key(ipv6(public, hosts.0)),
            login_ip_throttle_key(ipv6(other_public, hosts.0))
        );
        prop_assert_ne!(
            login_ip_throttle_key(ipv6(private, hosts.0)),
            login_ip_throttle_key(ipv6(private, hosts.1))
        );
        // The fast account lock stays per device even inside a shared /64.
        prop_assert_ne!(
            login_account_throttle_key(ipv6(public, hosts.0), &username),
            login_account_throttle_key(ipv6(public, hosts.1), &username)
        );
        let plain = IpAddr::V4(Ipv4Addr::from(v4));
        let mapped = IpAddr::V6(Ipv4Addr::from(v4).to_ipv6_mapped());
        prop_assert_eq!(login_ip_throttle_key(plain), login_ip_throttle_key(mapped));
        prop_assert_eq!(
            login_account_throttle_key(plain, &username),
            login_account_throttle_key(mapped, &username)
        );
    }

    // 7c4d23b2, e5948510: a sign-in that succeeds takes back the one charge
    // it made, and only from the counters it charged. A counter that
    // expired or was evicted and rebuilt since keeps every failure.
    #[test]
    fn a_refund_only_reaches_the_counter_it_charged(
        address in client_address(),
        username in "[a-z]{1,8}",
        earlier_failures in 0u32..4,
        meanwhile in prop::collection::vec(
            prop_oneof![
                Just(Meanwhile::FailsAgain),
                Just(Meanwhile::ExpiresThenFails),
                Just(Meanwhile::EvictedThenFails),
            ],
            0..4,
        ),
    ) {
        let keys = LoginThrottleKeys::new(address, &username);
        let mut attempts = HashMap::new();
        let mut now = NOW;
        for _ in 0..=earlier_failures {
            prop_assert!(record_login_failures_in(&mut attempts, keys.all(), now));
        }
        let charged = charged_runs(&attempts, keys.all());

        let mut rebuilt = false;
        for event in &meanwhile {
            match event {
                Meanwhile::FailsAgain => {}
                Meanwhile::ExpiresThenFails => {
                    now += LOGIN_LOCKOUT_SECONDS;
                    rebuilt = true;
                }
                Meanwhile::EvictedThenFails => {
                    attempts.clear();
                    rebuilt = true;
                }
            }
            prop_assert!(record_login_failures_in(&mut attempts, keys.all(), now));
        }

        let before = attempts.clone();
        refund_login_charge(&mut attempts, &charged);
        for key in keys.all() {
            let expected = before[key].failures - u32::from(!rebuilt);
            prop_assert_eq!(attempts[key].failures, expected, "{}", key);
        }
    }

    // 18d7f638: the app shells sign in with bearer tokens, so a cookie
    // arriving from one of their origins is not a session, unless the owner
    // listed that origin or it is the server's own address.
}

#[test]
fn app_shell_origins_carry_no_cookie_session_unless_configured_or_same_host() {
    for &origin in OFFICIAL_APP_ORIGINS {
        let authority = origin.split("://").nth(1).unwrap();
        for uppercase in [false, true] {
            for trailing_slash in [false, true] {
                let mut sent = if uppercase {
                    origin.to_ascii_uppercase()
                } else {
                    origin.to_string()
                };
                if trailing_slash {
                    sent.push('/');
                }
                for host in [
                    "library.example",
                    "192.168.1.20:4920",
                    authority,
                    &authority.to_ascii_uppercase(),
                ] {
                    for configured in [false, true] {
                        let mut headers = HeaderMap::new();
                        headers.insert(ORIGIN, sent.parse().unwrap());
                        headers.insert(HOST, host.parse().unwrap());
                        let allowed = build_csrf_allowed_origins(
                            &configured
                                .then(|| format!("{origin}/"))
                                .into_iter()
                                .collect::<Vec<_>>(),
                        );
                        let served_from_that_address = authority.eq_ignore_ascii_case(host);
                        assert_eq!(
                            cookie_from_untrusted_app_origin(&allowed, &headers),
                            !configured && !served_from_that_address,
                            "origin={sent} host={host} configured={configured}"
                        );
                    }
                }
            }
        }
    }

    let empty = build_csrf_allowed_origins(&[]);
    for origin in [None, Some("null"), Some("https://library.example")] {
        let mut headers = HeaderMap::new();
        headers.insert(HOST, "library.example".parse().unwrap());
        if let Some(value) = origin {
            headers.insert(ORIGIN, value.parse().unwrap());
        }
        assert!(!cookie_from_untrusted_app_origin(&empty, &headers));
    }
}

proptest! {
    #![proptest_config(Config { cases: 48, ..property_config() })]

    // efff2cf7, 8681b352, fb634a81: when the throttle is full, making room
    // for a new sign-in never lets anyone already refused back in, and
    // never forgets the failures of an address that is still within its
    // window.
    #[test]
    fn a_full_throttle_makes_room_without_forgiving_anyone(
        clients in prop::collection::vec(
            (client_address(), prop::sample::select(vec!["ada", "ben", "cy"])),
            1..10,
        ),
        counters in prop::collection::vec(counter(), 30),
    ) {
        let identities: Vec<LoginThrottleKeys> = clients
            .iter()
            .map(|(address, username)| LoginThrottleKeys::new(*address, username))
            .collect();
        let mut attempts = HashMap::new();
        let mut counters = counters.into_iter();
        for keys in &identities {
            for key in keys.all() {
                attempts
                    .entry(key.clone())
                    .or_insert_with(|| counters.next().expect("three counters a client"));
            }
        }
        // Fill the rest of the map with usernames under attack, which hold
        // locks, so room can only come from the clients above.
        for filler in 0..LOGIN_THROTTLE_MAX_ENTRIES - attempts.len() {
            attempts.insert(
                format!("user:filler{filler}"),
                LoginThrottle { failures: LOGIN_ACCOUNT_MAX_FAILURES, last_failure: NOW, run: 0 },
            );
        }
        let refused: Vec<bool> = identities
            .iter()
            .map(|keys| keys.is_locked(&attempts, NOW))
            .collect();
        let live_addresses: Vec<(String, u32)> = identities
            .iter()
            .map(|keys| keys.ip.clone())
            .filter(|key| !attempts[key].is_stale(NOW))
            .map(|key| (key.clone(), attempts[&key].failures))
            .collect();

        let newcomer = LoginThrottleKeys::new(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9)), "newcomer");
        prop_assert!(record_login_failures_in(&mut attempts, newcomer.all(), NOW));

        for (keys, was_refused) in identities.iter().zip(refused) {
            prop_assert!(!was_refused || keys.is_locked(&attempts, NOW), "{} was let back in", keys.account);
        }
        for (key, failures) in live_addresses {
            prop_assert_eq!(attempts.get(&key).map(|counter| counter.failures), Some(failures), "{}", key);
        }
    }
}

proptest! {
    #![proptest_config(property_config())]

    // Whatever a client forges in its own forwarded lines, a loopback proxy's
    // last value decides the address, whether that proxy merged into the
    // client's line or added a line of its own; a direct peer is never
    // overridden.
    #[test]
    fn only_the_proxys_last_forwarded_value_names_the_client(
        forged in prop::collection::vec(prop::collection::vec(client_address(), 1..4), 0..3),
        observed in client_address(),
        merged in any::<bool>(),
        direct in client_address(),
    ) {
        let join = |addresses: &[IpAddr]| {
            addresses.iter().map(IpAddr::to_string).collect::<Vec<_>>().join(", ")
        };
        let mut lines: Vec<String> = forged.iter().map(|line| join(line)).collect();
        match lines.last_mut() {
            Some(last) if merged => last.push_str(&format!(", {observed}")),
            _ => lines.push(observed.to_string()),
        }
        let mut headers = HeaderMap::new();
        for line in &lines {
            headers.append("x-forwarded-for", line.parse().unwrap());
        }
        prop_assert_eq!(
            request_client_ip(SocketAddr::from(([127, 0, 0, 1], 4000)), &headers),
            observed
        );
        prop_assert_eq!(request_client_ip(SocketAddr::new(direct, 4000), &headers), direct);
    }
}
