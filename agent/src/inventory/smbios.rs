//! Lecture de la table SMBIOS brute (Windows : `GetSystemFirmwareTable('RSMB')`), sans WMI :
//! constructeur, modèle et numéro de série (structure 1), type de châssis (structure 3).

use super::useful;

#[derive(Debug, Default, PartialEq)]
pub struct Info {
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub serial: Option<String>,
    pub chassis: Option<u8>,
}

/// `raw` : en-tête RawSMBIOSData (8 octets, longueur de la table en 4..8), puis les structures — type,
/// longueur de la partie formatée, poignée, champs, chaînes terminées par un double zéro.
/// Une table tronquée donne ce qui a pu être lu.
pub fn parse(raw: &[u8]) -> Info {
    let mut info = Info::default();
    let Some((&[_, _, _, _, l0, l1, l2, l3], mut table)) = raw.split_first_chunk::<8>() else { return info };
    table = &table[..table.len().min(u32::from_le_bytes([l0, l1, l2, l3]) as usize)];
    while let [kind, length, ..] = *table
        && length >= 4
        && let Some((fields, rest)) = table.split_at_checked(length.into())
    {
        let (strings, next) = strings(rest);
        let pick = |at: usize| match fields[at] {
            0 => None,
            index => strings.get(usize::from(index) - 1).and_then(|text| useful(text)),
        };
        match kind {
            1 if fields.len() >= 8 => {
                (info.manufacturer, info.product, info.serial) = (pick(4), pick(5), pick(7));
            }
            // Le bit 7 signale un verrou de châssis.
            3 if fields.len() >= 6 => info.chassis = info.chassis.or(Some(fields[5] & 0x7F)),
            127 => break, // fin de table
            _ => {}
        }
        table = next;
    }
    info
}

/// Les chaînes d'une structure, jusqu'au double zéro, et ce qui suit.
fn strings(mut rest: &[u8]) -> (Vec<String>, &[u8]) {
    let mut found = Vec::new();
    if let [0, 0, next @ ..] = rest {
        return (found, next);
    }
    while let Some(end) = rest.iter().position(|byte| *byte == 0) {
        found.push(rest[..end].iter().map(|b| if b.is_ascii() { char::from(*b) } else { '?' }).collect());
        rest = &rest[end + 1..];
        if let [0, next @ ..] = rest {
            return (found, next);
        }
    }
    (found, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Structure SMBIOS : type, longueur, poignée, champs, chaînes, double zéro.
    fn structure(kind: u8, fields: &[u8], strings: &[&str]) -> Vec<u8> {
        let mut bytes = vec![kind, 4 + fields.len() as u8, 0, 0];
        bytes.extend(fields);
        for text in strings {
            bytes.extend(text.as_bytes());
            bytes.push(0);
        }
        bytes.extend(if strings.is_empty() { &[0, 0][..] } else { &[0] });
        bytes
    }

    fn raw(structures: &[Vec<u8>]) -> Vec<u8> {
        let table = structures.concat();
        [&[0, 3, 4, 0], &(table.len() as u32).to_le_bytes()[..], &table].concat()
    }

    #[test]
    fn smbios_constructeur_modele_serie_et_chassis() {
        let full = raw(&[
            structure(0, &[1, 2], &["Dell Inc.", "1.2.3"]), // BIOS : ignoré
            structure(1, &[1, 2, 3, 4], &["Dell Inc.", "Latitude 7450", "1.0", "5CG1234XYZ"]),
            structure(3, &[1, 0x8A], &["Dell Inc."]), // châssis 10 (portable), bit de verrou levé
            structure(127, &[], &[]),
        ]);
        let expected = Info {
            manufacturer: Some("Dell Inc.".into()),
            product: Some("Latitude 7450".into()),
            serial: Some("5CG1234XYZ".into()),
            chassis: Some(10),
        };
        assert_eq!(parse(&full), expected);

        let filler = raw(&[structure(1, &[1, 2, 0, 3], &["To Be Filled By O.E.M.", "System Product Name", "Default string"])]);
        assert_eq!(parse(&filler), Info::default());
        // Table tronquée, à n'importe quel octet : on garde ce qui a été lu, sans défaut.
        for end in 0..full.len() {
            parse(&full[..end]);
        }
        assert_eq!(parse(&full[..full.len() - 12]).manufacturer.as_deref(), Some("Dell Inc."));
        // Une longueur annoncée trop grande, ou un numéro de chaîne sans chaîne.
        parse(&[0, 3, 4, 0, 255, 255, 255, 255, 1, 8, 0, 0, 9, 9, 9, 9, 0, 0]);
    }
}
