//! Inventaire sous Windows : système et type (registre), constructeur, modèle, numéro de série et
//! châssis (table SMBIOS), logiciels installés pour la machine (clés « Uninstall » de HKLM, en 64 et
//! 32 bits — jamais celles d'un profil d'utilisateur), services démarrés.

use std::ffi::CStr;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::ERROR_MORE_DATA;
use windows_sys::Win32::NetworkManagement::IpHelper::{FIXED_INFO_W2KSP1, GetNetworkParams};
use windows_sys::Win32::Networking::WinSock::{
    ADDRINFOW, AI_CANONNAME, FreeAddrInfoW, GetAddrInfoW, SOCK_STREAM, WSADATA, WSAStartup,
};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW, OpenSCManagerW, SC_ENUM_PROCESS_INFO,
    SC_MANAGER_CONNECT, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_RUNNING, SERVICE_STATE_ALL, SERVICE_WIN32,
};
use windows_sys::Win32::System::SystemInformation::{ComputerNameDnsHostname, GetComputerNameExW, GetSystemFirmwareTable, RSMB};
use winreg::RegKey;
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY};

use super::{clean, distinct_services, distinct_software, kind_of_chassis, mac, names, smbios, windows_facts};
use crate::report::{MAX_INTERFACES, NetworkInterface, Report, Software, version};

pub fn collect() -> Report {
    let names = names(&host_name(), domain_name().as_deref(), canonical_name);
    let current = machine(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", KEY_WOW64_64KEY);
    let current = |name: &str| current.as_ref().and_then(|key| text(key, name));
    let product_type = machine(r"SYSTEM\CurrentControlSet\Control\ProductOptions", KEY_WOW64_64KEY)
        .and_then(|key| text(&key, "ProductType"))
        .unwrap_or_default();
    let smbios = smbios::parse(&firmware_table());
    Report {
        hostname: names.hostname,
        fqdn: names.fqdn,
        domain: names.domain,
        operating_system: current("ProductName")
            .and_then(|name| windows_facts::os_name(&name, current("CurrentBuild").as_deref())),
        os_version: current("DisplayVersion").or_else(|| current("ReleaseId")).and_then(|v| clean(&v, 30)),
        kind: windows_facts::kind_of_product(&product_type).or(smbios.chassis.and_then(kind_of_chassis)).map(Into::into),
        manufacturer: smbios.manufacturer,
        model: smbios.product,
        serial_number: smbios.serial,
        interfaces: interfaces(),
        software: distinct_software(software()),
        services: distinct_services(services()),
        agent_version: version().into(),
    }
}

/// Clé de HKLM, dans la vue 64 ou 32 bits.
fn machine(path: &str, view: u32) -> Option<RegKey> {
    RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(path, KEY_READ | view).ok()
}

fn text(key: &RegKey, name: &str) -> Option<String> {
    key.get_value(name).ok()
}

fn software() -> Vec<Software> {
    let mut found = Vec::new();
    for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
        let Some(root) = machine(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", view) else { continue };
        for key in root.enum_keys().flatten().filter_map(|name| root.open_subkey_with_flags(name, KEY_READ | view).ok()) {
            // Composants système et mises à jour d'un produit : pas des logiciels installés à part.
            if key.get_value::<u32, _>("SystemComponent").is_ok_and(|v| v == 1) || key.get_raw_value("ParentKeyName").is_ok() {
                continue;
            }
            if let Some(name) = text(&key, "DisplayName").and_then(|name| clean(&name, 200)) {
                found.push(Software { name, version: text(&key, "DisplayVersion").and_then(|v| clean(&v, 100)) });
            }
        }
    }
    found
}

/// Interfaces réseau actives, hors boucle locale et tunnels : nom, MAC, adresses.
fn interfaces() -> Vec<NetworkInterface> {
    use ipconfig::{IfType, OperStatus};
    ipconfig::get_adapters()
        .unwrap_or_default()
        .iter()
        .filter(|a| a.oper_status() == OperStatus::IfOperStatusUp)
        .filter(|a| !matches!(a.if_type(), IfType::SoftwareLoopback | IfType::Tunnel))
        .filter_map(|a| {
            let addresses: Vec<_> =
                a.ip_addresses().iter().filter(|ip| !ip.is_loopback()).take(16).map(ToString::to_string).collect();
            let mac = a.physical_address().and_then(mac);
            (mac.is_some() || !addresses.is_empty()).then(|| NetworkInterface {
                name: clean(a.friendly_name(), 200),
                mac,
                addresses,
            })
        })
        .take(MAX_INTERFACES)
        .collect()
}

/// Services Windows démarrés (ni pilotes, ni services arrêtés).
fn services() -> Vec<String> {
    let mut found = Vec::new();
    // SAFETY: le gestionnaire ouvert est fermé une fois. Le tampon est aligné pour les structures que
    // l'appel y écrit et sa taille lui est donnée ; seules les `count` premières, qu'il dit avoir écrites,
    // sont lues, et leurs noms pointent dans ce même tampon, encore vivant.
    unsafe {
        let manager = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE);
        if manager.is_null() {
            return found;
        }
        let mut buffer = vec![0u64; 32 * 1024];
        let mut resume = 0;
        loop {
            let (mut needed, mut count) = (0, 0);
            let done = EnumServicesStatusExW(
                manager,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                buffer.as_mut_ptr().cast(),
                size_of_val(buffer.as_slice()) as u32,
                &mut needed,
                &mut count,
                &mut resume,
                null(),
            );
            let more = done == 0 && std::io::Error::last_os_error().raw_os_error() == Some(ERROR_MORE_DATA as i32);
            if done == 0 && !more {
                break;
            }
            for service in std::slice::from_raw_parts(buffer.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(), count as usize) {
                if service.ServiceStatusProcess.dwCurrentState == SERVICE_RUNNING {
                    found.extend(wide(service.lpServiceName));
                }
            }
            if !more || count == 0 {
                break;
            }
        }
        CloseServiceHandle(manager);
    }
    found
}

/// Table SMBIOS brute ; vide si le micrologiciel n'en donne pas.
fn firmware_table() -> Vec<u8> {
    // SAFETY: le premier appel ne fait que demander la taille ; le second écrit dans un tampon de cette taille.
    unsafe {
        let size = GetSystemFirmwareTable(RSMB, 0, null_mut(), 0);
        let mut buffer = vec![0u8; size as usize];
        let written = GetSystemFirmwareTable(RSMB, 0, buffer.as_mut_ptr(), size);
        if written == size { buffer } else { Vec::new() }
    }
}

fn host_name() -> String {
    let mut buffer = [0u16; 256];
    let mut length = buffer.len() as u32;
    // SAFETY: `length` donne la taille du tampon en caractères, puis reçoit le nombre écrit.
    let done = unsafe { GetComputerNameExW(ComputerNameDnsHostname, buffer.as_mut_ptr(), &mut length) };
    if done == 0 { String::new() } else { String::from_utf16_lossy(&buffer[..length as usize]) }
}

/// Domaine du poste, tel que le donne la configuration du réseau.
fn domain_name() -> Option<String> {
    let mut size = 0;
    // SAFETY: le premier appel ne fait que demander la taille ; le second écrit dans un tampon de cette
    // taille au moins, aligné pour la structure, dont le nom est un tableau d'octets terminé par un zéro.
    unsafe {
        GetNetworkParams(null_mut(), &mut size);
        let mut buffer = vec![0u64; (size as usize).max(size_of::<FIXED_INFO_W2KSP1>()).div_ceil(8)];
        size = size_of_val(buffer.as_slice()) as u32;
        let info = buffer.as_mut_ptr().cast::<FIXED_INFO_W2KSP1>();
        if GetNetworkParams(info, &mut size) != 0 {
            return None;
        }
        Some(CStr::from_ptr((&raw const (*info).DomainName).cast()).to_string_lossy().into_owned())
    }
}

/// Nom complet du poste, tel que le donne la résolution de noms.
fn canonical_name(host: &str) -> Option<String> {
    let host: Vec<u16> = host.encode_utf16().chain([0]).collect();
    // SAFETY: WSADATA et ADDRINFOW sont des structures C dont tous les champs admettent zéro ; `host` est
    // terminé par un zéro ; en cas de succès, la liste rendue est lue puis libérée une seule fois.
    unsafe {
        let mut data: WSADATA = std::mem::zeroed();
        if WSAStartup(0x0202, &mut data) != 0 {
            return None;
        }
        let mut hints: ADDRINFOW = std::mem::zeroed();
        hints.ai_flags = AI_CANONNAME as i32;
        hints.ai_socktype = SOCK_STREAM;
        let mut found = null_mut();
        if GetAddrInfoW(host.as_ptr(), null(), &hints, &mut found) != 0 || found.is_null() {
            return None;
        }
        let name = wide((*found).ai_canonname);
        FreeAddrInfoW(found);
        name
    }
}

/// Chaîne UTF-16 terminée par un zéro.
///
/// # Safety
/// `text` est nul, ou pointe une chaîne terminée par un zéro, vivante pendant l'appel.
unsafe fn wide(text: *const u16) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: garanti par l'appelant ; la lecture s'arrête au zéro final.
    unsafe {
        let length = (0..).take_while(|at| *text.add(*at) != 0).count();
        Some(String::from_utf16_lossy(std::slice::from_raw_parts(text, length)))
    }
}
