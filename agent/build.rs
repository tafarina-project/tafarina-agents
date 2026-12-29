//! Propriétés du fichier Windows (nom du produit, version) : les outils de déploiement y lisent la version installée.

fn main() {
    println!("cargo:rerun-if-env-changed=TAFARINA_AGENT_VERSION");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let version = std::env::var("TAFARINA_AGENT_VERSION").unwrap_or_else(|_| "0.0.0-dev".into());
    let mut numbers = version.split(['-', '+']).next().unwrap_or("").split('.').map(|n| n.parse::<u16>().unwrap_or(0));
    let mut next = || u64::from(numbers.next().unwrap_or(0));
    let packed = next() << 48 | next() << 32 | next() << 16;
    let mut resource = winresource::WindowsResource::new();
    resource
        .set("ProductName", "Tafarina")
        .set("FileDescription", "Tafarina, inventaire du poste")
        .set("OriginalFilename", "tafarina-agent.exe")
        .set("ProductVersion", &version)
        .set("FileVersion", &version)
        .set_version_info(winresource::VersionInfo::FILEVERSION, packed)
        .set_version_info(winresource::VersionInfo::PRODUCTVERSION, packed);
    if let Err(error) = resource.compile() {
        println!("cargo:warning=propriétés du fichier Windows absentes : {error}");
    }
}
