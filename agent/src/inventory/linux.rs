//! Inventaire sous Linux, lu comme le fait le collecteur SSH de l'API (CFG-52) : os-release,
//! DMI (`/sys/class/dmi/id` ; le numéro de série, réservé à root, est rendu lisible au groupe de
//! l'agent par l'installation), paquets dpkg, rpm ou apk, services systemd actifs.

use super::clean;
use crate::report::Software;

#[cfg(not(windows))]
pub use system::collect;

/// Nom du système : `PRETTY_NAME` d'os-release, sinon `NAME` et `VERSION_ID`.
fn os_name(os_release: &str) -> Option<String> {
    let value = |key: &str| {
        os_release
            .lines()
            .filter_map(|line| line.trim().split_once('='))
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value.trim_matches(['"', '\'']))
    };
    match value("PRETTY_NAME") {
        Some(name) => clean(name, 150),
        None => clean(&[value("NAME"), value("VERSION_ID")].into_iter().flatten().collect::<Vec<_>>().join(" "), 150),
    }
}

/// Paquets : « nom⇥version » (dpkg, rpm) ou « nom-version-rN » (apk).
fn packages(text: &str) -> impl Iterator<Item = Software> {
    text.lines().map(str::trim).filter_map(|line| {
        let (name, version) = line.split_once('\t').or_else(|| {
            // apk : « musl-1.2.5-r1 » → musl, 1.2.5-r1 (la version commence au premier segment chiffré).
            let numbered = |at: &usize| line[at + 1..].starts_with(|c: char| c.is_ascii_digit());
            let at = line.match_indices('-').map(|(at, _)| at).find(numbered)?;
            Some((&line[..at], &line[at + 1..]))
        })?;
        Some(Software { name: clean(name, 200)?, version: clean(version, 100) })
    })
}

/// Services systemd en cours : « ssh.service loaded active running … » → « ssh ».
fn services(text: &str) -> impl Iterator<Item = String> {
    text.lines().filter_map(|line| line.split_whitespace().next()?.strip_suffix(".service")).map(str::to_owned)
}

#[cfg(not(windows))]
mod system {
    use std::ffi::{CStr, CString};
    use std::io::Read;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    use std::{fs, ptr, thread};

    use super::super::{distinct_services, distinct_software, kind_of_chassis, mac, names, useful};
    use super::*;
    use crate::report::{MAX_INTERFACES, NetworkInterface, Report, version};

    pub fn collect() -> Report {
        let dmi = |name: &str| read(&format!("/sys/class/dmi/id/{name}"));
        let host = read("/proc/sys/kernel/hostname").unwrap_or_default();
        let names = names(&host, read("/proc/sys/kernel/domainname").as_deref(), canonical_name);
        let chassis = dmi("chassis_type").and_then(|text| text.trim().parse().ok());
        let units = run("systemctl", &["list-units", "--type=service", "--state=running", "--no-legend", "--plain"]);
        Report {
            hostname: names.hostname,
            fqdn: names.fqdn,
            domain: names.domain,
            operating_system: read("/etc/os-release").and_then(|text| os_name(&text)),
            os_version: None,
            kind: Some(chassis.and_then(kind_of_chassis).unwrap_or("server").into()),
            manufacturer: dmi("sys_vendor").and_then(|v| useful(&v)),
            model: dmi("product_name").and_then(|v| useful(&v)),
            serial_number: dmi("product_serial").and_then(|v| useful(&v)),
            interfaces: interfaces(),
            software: distinct_software(packages(&installed().unwrap_or_default())),
            services: distinct_services(services(&units.unwrap_or_default())),
            agent_version: version().into(),
        }
    }

    fn installed() -> Option<String> {
        run("dpkg-query", &["-W", "-f=${Package}\t${Version}\n"])
            .or_else(|| run("rpm", &["-qa", "--qf", "%{NAME}\t%{VERSION}-%{RELEASE}\n"]))
            .or_else(|| run("apk", &["info", "-v"]))
    }

    fn read(path: &str) -> Option<String> {
        fs::read(path).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Lance une commande de lecture, sans interpréteur ; absente, muette, en échec ou trop longue, rien.
    fn run(command: &str, args: &[&str]) -> Option<String> {
        // Le canal de systemd est celui du service, pas des commandes qu'il lance.
        let mut child = Command::new(command)
            .args(args)
            .env_remove("NOTIFY_SOCKET")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut stdout = child.stdout.take()?;
        let output = thread::spawn(move || {
            let mut bytes = Vec::new();
            stdout.read_to_end(&mut bytes).map(|_| bytes)
        });
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if started.elapsed() < Duration::from_secs(30) => thread::sleep(Duration::from_millis(20)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        };
        let bytes = output.join().ok()?.ok()?;
        (status.success() && !bytes.is_empty()).then(|| String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Nom complet du poste, tel que le donnent `/etc/hosts` ou le DNS.
    fn canonical_name(host: &str) -> Option<String> {
        let host = CString::new(host).ok()?;
        // SAFETY: `addrinfo` est une structure C dont tous les champs admettent zéro.
        let mut hints: libc::addrinfo = unsafe { std::mem::zeroed() };
        hints.ai_flags = libc::AI_CANONNAME;
        hints.ai_socktype = libc::SOCK_STREAM;
        let mut found = ptr::null_mut();
        // SAFETY: les pointeurs d'entrée sont vivants pendant l'appel ; en cas de succès, `found` est une
        // liste allouée par getaddrinfo, lue puis rendue une seule fois par freeaddrinfo.
        unsafe {
            if libc::getaddrinfo(host.as_ptr(), ptr::null(), &hints, &mut found) != 0 || found.is_null() {
                return None;
            }
            let name = (*found).ai_canonname;
            let name = (!name.is_null()).then(|| CStr::from_ptr(name).to_string_lossy().into_owned());
            libc::freeaddrinfo(found);
            name
        }
    }

    /// Interfaces réseau actives, hors boucle locale et tunnels : nom, MAC, adresses.
    fn interfaces() -> Vec<NetworkInterface> {
        // ARPHRD_TUNNEL, TUNNEL6, LOOPBACK, SIT, IPGRE.
        const SKIPPED: [&str; 5] = ["768", "769", "772", "776", "778"];
        addresses()
            .into_iter()
            .filter_map(|(name, addresses)| {
                let fact = |fact: &str| read(&format!("/sys/class/net/{name}/{fact}")).map(|text| text.trim().to_owned());
                if SKIPPED.contains(&fact("type")?.as_str()) {
                    return None;
                }
                let hardware: Option<Vec<u8>> =
                    fact("address").and_then(|text| text.split(':').map(|byte| u8::from_str_radix(byte, 16).ok()).collect());
                let addresses: Vec<String> =
                    addresses.iter().filter(|a| !a.is_loopback()).take(16).map(IpAddr::to_string).collect();
                let mac = hardware.and_then(|bytes| mac(&bytes));
                (mac.is_some() || !addresses.is_empty()).then(|| NetworkInterface { name: clean(&name, 200), mac, addresses })
            })
            .take(MAX_INTERFACES)
            .collect()
    }

    /// Chaque interface active et ses adresses, dans l'ordre du noyau. Active : lien établi (`IFF_LOWER_UP`) ;
    /// l'état d'`operstate` reste « unknown » pour un VPN ou un réseau virtuel qui fonctionne.
    fn addresses() -> Vec<(String, Vec<IpAddr>)> {
        let mut found: Vec<(String, Vec<IpAddr>)> = Vec::new();
        let mut list = ptr::null_mut();
        // SAFETY: `list` reçoit une liste chaînée allouée par getifaddrs, parcourue tant que ses pointeurs
        // ne sont pas nuls, puis rendue une seule fois. Une adresse n'est lue sous son type (sockaddr_in,
        // sockaddr_in6) que si sa famille l'annonce, et sans supposer son alignement.
        unsafe {
            if libc::getifaddrs(&mut list) != 0 {
                return found;
            }
            let mut entry = list;
            while let Some(interface) = entry.as_ref() {
                entry = interface.ifa_next;
                if interface.ifa_flags & libc::IFF_LOWER_UP as libc::c_uint == 0 {
                    continue;
                }
                let name = CStr::from_ptr(interface.ifa_name).to_string_lossy();
                // « eth0:1 » est un alias d'eth0.
                let name = name.split(':').next().unwrap_or_default();
                let at = found.iter().position(|(known, _)| known == name).unwrap_or_else(|| {
                    found.push((name.to_owned(), Vec::new()));
                    found.len() - 1
                });
                let address = interface.ifa_addr;
                match (!address.is_null()).then(|| i32::from((*address).sa_family)) {
                    Some(libc::AF_INET) => {
                        let v4 = address.cast::<libc::sockaddr_in>().read_unaligned();
                        found[at].1.push(Ipv4Addr::from(u32::from_be(v4.sin_addr.s_addr)).into());
                    }
                    Some(libc::AF_INET6) => {
                        let v6 = address.cast::<libc::sockaddr_in6>().read_unaligned();
                        found[at].1.push(Ipv6Addr::from(v6.sin6_addr.s6_addr).into());
                    }
                    _ => {}
                }
            }
            libc::freeifaddrs(list);
        }
        found
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn commande_lue_absente_ou_en_echec() {
            assert_eq!(run("echo", &["bonjour"]).as_deref(), Some("bonjour\n"));
            assert_eq!(run("false", &[]), None);
            assert_eq!(run("commande-qui-n-existe-pas", &[]), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_systeme_paquets_et_services() {
        let name = |text| os_name(text);
        assert_eq!(
            name("NAME=\"Ubuntu\"\nVERSION_ID=\"24.04\"\nPRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\n").as_deref(),
            Some("Ubuntu 24.04.1 LTS")
        );
        assert_eq!(name("# commentaire\nNAME='Alpine Linux'\nVERSION_ID=3.21.0\n").as_deref(), Some("Alpine Linux 3.21.0"));
        assert_eq!(name(""), None);

        let found: Vec<_> =
            packages("openssh-server\t1:9.6p1-3ubuntu13\ncurl\t8.5.0-2\nmusl-1.2.5-r1\n\nsans-version\nabc-utils-2-r0\n")
                .map(|s| (s.name, s.version.unwrap_or_default()))
                .collect();
        let expected =
            [("openssh-server", "1:9.6p1-3ubuntu13"), ("curl", "8.5.0-2"), ("musl", "1.2.5-r1"), ("abc-utils", "2-r0")];
        assert_eq!(found, expected.map(|(n, v)| (n.to_owned(), v.to_owned())));

        let found: Vec<_> = services(
            "ssh.service loaded active running OpenBSD Secure Shell server\n  cron.service loaded active running Cron\n\
             systemd-journald.socket loaded active running\n",
        )
        .collect();
        assert_eq!(found, ["ssh", "cron"]);
    }
}
