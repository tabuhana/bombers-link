// The picture a Windows program carries for itself. It is read out of the file, and the program isn't run for it.

const PICTURE: u32 = 3;
const PICTURES: u32 = 14;

// The biggest one, as an .ico file of its own.
pub fn icon(program: &[u8]) -> Option<Vec<u8>> {
    let all = Resources::of(program)?;
    let list = all.first(PICTURES)?;
    let count = usize::from(u16_at(list, 4)?);
    // Fourteen bytes about each, and the last two are its number. Nothing for the width means 256.
    let abouts = (0..count.min(100)).filter_map(|at| list.get(6 + at * 14..20 + at * 14));
    let about = abouts.max_by_key(|about| (if about[0] == 0 { 256 } else { u32::from(about[0]) }, u16_at(about, 6)))?;
    let picture = all.numbered(PICTURE, u32::from(u16_at(about, 12)?))?;
    let mut ico = vec![0, 0, 1, 0, 1, 0];
    ico.extend(&about[..8]);
    ico.extend(u32::try_from(picture.len()).ok()?.to_le_bytes());
    ico.extend(22u32.to_le_bytes());
    ico.extend(picture);
    Some(ico)
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

struct Resources<'a> {
    // From where they start in the file, and where they would be once the program runs.
    bytes: &'a [u8],
    runs_at: u32,
}

impl<'a> Resources<'a> {
    fn of(program: &'a [u8]) -> Option<Self> {
        let head = u32_at(program, 60)? as usize;
        if !program.starts_with(b"MZ") || program.get(head..head.checked_add(4)?)? != b"PE\0\0" {
            return None;
        }
        let (parts, more) = (usize::from(u16_at(program, head + 6)?), usize::from(u16_at(program, head + 20)?));
        let part = |at: usize| {
            let at = head + 24 + more + at * 40;
            let is_it = program.get(at..at + 8)?.starts_with(b".rsrc");
            is_it.then_some((u32_at(program, at + 12)?, u32_at(program, at + 16)? as usize, u32_at(program, at + 20)? as usize))
        };
        let (runs_at, long, from) = (0..parts).find_map(part)?;
        Some(Self { bytes: program.get(from..from.checked_add(long)?)?, runs_at })
    }

    // A list is a list of lists: first by kind, then by name or number, then by language.
    fn entries(&self, list: usize) -> impl Iterator<Item = (u32, u32)> + use<'a> {
        let bytes = self.bytes;
        let count = |at| u16_at(bytes, list + at).map_or(0, usize::from);
        let count = (count(12) + count(14)).min(4096);
        (0..count).filter_map(move |at| Some((u32_at(bytes, list + 16 + at * 8)?, u32_at(bytes, list + 20 + at * 8)?)))
    }

    fn of_kind(&self, kind: u32) -> Option<usize> {
        self.entries(0).find(|(number, _)| *number == kind).and_then(|(_, to)| below(to))
    }

    fn first(&self, kind: u32) -> Option<&'a [u8]> {
        self.what(self.entries(self.of_kind(kind)?).next()?.1)
    }

    fn numbered(&self, kind: u32, wanted: u32) -> Option<&'a [u8]> {
        self.what(self.entries(self.of_kind(kind)?).find(|(number, _)| *number == wanted)?.1)
    }

    fn what(&self, to: u32) -> Option<&'a [u8]> {
        let about = self.entries(below(to)?).next()?.1 as usize;
        let from = u32_at(self.bytes, about)?.checked_sub(self.runs_at)? as usize;
        self.bytes.get(from..from.checked_add(u32_at(self.bytes, about + 4)? as usize)?)
    }
}

// The highest bit says that it is another list.
fn below(to: u32) -> Option<usize> {
    (to >> 31 == 1).then_some((to & 0x7fff_ffff) as usize)
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn a_real_program_has_one() {
        let windows = PathBuf::from(env::var_os("SystemRoot").unwrap());
        let ico = icon(&std::fs::read(windows.join("regedit.exe")).unwrap()).unwrap();
        let picture = image::load_from_memory(&ico).unwrap();
        assert_eq!(picture.width(), 256);
    }

    #[test]
    fn a_broken_one_has_none() {
        let windows = PathBuf::from(env::var_os("SystemRoot").unwrap());
        let whole = std::fs::read(windows.join("regedit.exe")).unwrap();
        assert!(icon(b"").is_none() && icon(b"MZ").is_none() && icon(&whole[..whole.len() / 2]).is_none());
        // Whatever stands where something is expected, it only ever finds nothing.
        let from = u32_at(&whole, 60).unwrap() as usize;
        for at in (from..from + 2000).step_by(3) {
            let mut wrong = whole.clone();
            wrong[at] = 0xff;
            let _ = icon(&wrong);
        }
    }
}
