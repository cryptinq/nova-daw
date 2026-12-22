//! VST2 preset files: `.fxp` (one program) and `.fxb` (a bank), in both of their forms, a list
//! of parameters or a chunk written by the plug-in. Big-endian.

#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Params(Vec<f32>),
    Chunk(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Preset {
    pub uid: i32,
    pub version: i32,
    pub bank: bool,
    pub content: Content,
}

const PROGRAM_NAME: usize = 28;
const BANK_RESERVED: usize = 128;

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.0.len() < n {
            return Err("the preset file is cut short".to_owned());
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }

    fn int(&mut self) -> Result<i32, String> {
        Ok(self.bytes(4)?.iter().fold(0i32, |a, b| (a << 8) | *b as i32))
    }
}

pub fn read(data: &[u8]) -> Result<Preset, String> {
    let mut r = Reader(data);
    if r.bytes(4)? != b"CcnK" {
        return Err("not a VST2 preset file".to_owned());
    }
    r.int()?;
    let magic: [u8; 4] = r.bytes(4)?.try_into().unwrap_or_default();
    let _format = r.int()?;
    let (uid, version, count) = (r.int()?, r.int()?, r.int()?.max(0) as usize);
    let (bank, content) = match &magic {
        b"FxCk" => {
            r.bytes(PROGRAM_NAME)?;
            let v: Result<Vec<f32>, String> = (0..count).map(|_| Ok(f32::from_bits(r.int()? as u32))).collect();
            (false, Content::Params(v?))
        }
        b"FPCh" | b"FBCh" => {
            let bank = &magic == b"FBCh";
            r.bytes(if bank { BANK_RESERVED } else { PROGRAM_NAME })?;
            let n = r.int()?.max(0) as usize;
            (bank, Content::Chunk(r.bytes(n)?.to_vec()))
        }
        b"FxBk" => {
            // Programs one after the other; the current one is what the bank sounds like.
            let current = r.int()?.max(0) as usize;
            r.bytes(BANK_RESERVED - 4)?;
            let mut rest = r.0;
            for _ in 0..current.min(count.saturating_sub(1)) {
                let size = Reader(rest.get(4..).unwrap_or_default()).int()?.max(0) as usize;
                rest = rest.get(8 + size..).ok_or("the bank file is cut short")?;
            }
            return Ok(Preset { bank: true, ..read(rest)? });
        }
        _ => return Err("unknown kind of VST2 preset".to_owned()),
    };
    Ok(Preset { uid, version, bank, content })
}

pub fn write(p: &Preset, name: &str, params: usize) -> Vec<u8> {
    let mut body = Vec::new();
    let int = |v: i32, out: &mut Vec<u8>| out.extend(v.to_be_bytes());
    let magic: &[u8; 4] = match (&p.content, p.bank) {
        (Content::Params(_), _) => b"FxCk",
        (Content::Chunk(_), false) => b"FPCh",
        (Content::Chunk(_), true) => b"FBCh",
    };
    body.extend(magic);
    int(1, &mut body);
    int(p.uid, &mut body);
    int(p.version, &mut body);
    // A bank of one program.
    int(if p.bank { 1 } else { params as i32 }, &mut body);
    if p.bank {
        body.extend([0u8; BANK_RESERVED]);
    } else {
        let mut field = [0u8; PROGRAM_NAME];
        for (a, b) in field.iter_mut().zip(name.bytes().filter(u8::is_ascii).take(PROGRAM_NAME - 1)) {
            *a = b;
        }
        body.extend(field);
    }
    match &p.content {
        Content::Params(v) => v.iter().for_each(|x| body.extend(x.to_bits().to_be_bytes())),
        Content::Chunk(c) => {
            int(c.len() as i32, &mut body);
            body.extend(c);
        }
    }
    let mut out = b"CcnK".to_vec();
    int(body.len() as i32, &mut out);
    out.extend(body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_and_banks_read_back() {
        for (bank, content) in [
            (false, Content::Params(vec![0.25, 1.0])),
            (false, Content::Chunk(vec![1, 2, 3])),
            (true, Content::Chunk(vec![9; 300])),
        ] {
            let p = Preset { uid: 0x4e6f_7661, version: 3, bank, content };
            let bytes = write(&p, "Näme", 2);
            assert_eq!(read(&bytes).unwrap(), p);
            for cut in 0..bytes.len() {
                assert!(read(&bytes[..cut]).is_err());
            }
        }
    }
}
