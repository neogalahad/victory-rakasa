//! Disposable, checksummed offset index for the append-only recipe corpus.
use super::*;
#[derive(Clone)]
pub(super) struct Recipe { pub key: [u8;16], pub at: u64, pub len: u32 }
pub(super) struct Index {
    pub recipes: Vec<Recipe>,
    pub shaders: HashMap<[u8;32], (u8,u64,u32)>,
}
const MAGIC: &[u8;8] = b"VRKIDX01";
fn stamp(dir: &Path) -> std::io::Result<[u8;32]> {
    let mut hash = blake3::Hasher::new();
    for name in [SHADERS, PIPELINES] {
        let mut f = std::fs::File::open(dir.join(name))?;
        let m = f.metadata()?;
        hash.update(&m.len().to_le_bytes());
        let time = m.modified()?.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        hash.update(&time.to_le_bytes());
        // Also catch replacement/corruption near either end, without reading the full corpus.
        for at in [0, m.len().saturating_sub(65536)] {
            f.seek(SeekFrom::Start(at))?;
            let mut bytes = vec![0; (m.len()-at).min(65536) as usize];
            f.read_exact(&mut bytes)?; hash.update(&bytes);
        }
    }
    Ok(*hash.finalize().as_bytes())
}
fn encode(index: &Index, stamp: &[u8;32]) -> Vec<u8> {
    let mut out = MAGIC.to_vec(); out.extend(stamp);
    out.extend((index.recipes.len() as u64).to_le_bytes());
    for r in &index.recipes { out.extend(r.key);out.extend(r.at.to_le_bytes());out.extend(r.len.to_le_bytes()); }
    out.extend((index.shaders.len() as u64).to_le_bytes());
    for (key,(stage,at,len)) in &index.shaders { out.extend(key);out.push(*stage);out.extend(at.to_le_bytes());out.extend(len.to_le_bytes()); }
    let sum = blake3::hash(&out);out.extend(sum.as_bytes());out
}
fn decode(bytes: &[u8], stamp: &[u8;32]) -> Option<Index> {
    if bytes.len()<88 || bytes.get(..8)?!=MAGIC || bytes.get(8..40)?!=stamp { return None; }
    let (body,sum)=bytes.split_at(bytes.len()-32);
    if blake3::hash(body).as_bytes()!=sum { return None; }
    let mut rest=&body[40..];
    fn take<const N:usize>(rest:&mut &[u8])->Option<[u8;N]> {
        let (head,tail)=rest.split_first_chunk::<N>()?;*rest=tail;Some(*head)
    }
    let n=u64::from_le_bytes(take(&mut rest)?);
    if n>rest.len() as u64/28 { return None; }
    let mut recipes=Vec::with_capacity(n as usize);
    for _ in 0..n { recipes.push(Recipe {key:take(&mut rest)?,at:u64::from_le_bytes(take(&mut rest)?),len:u32::from_le_bytes(take(&mut rest)?)}); }
    let n=u64::from_le_bytes(take(&mut rest)?);
    if n>rest.len() as u64/45 { return None; }
    let mut shaders=HashMap::with_capacity(n as usize);
    for _ in 0..n {
        let key=take(&mut rest)?;let stage=take::<1>(&mut rest)?[0];
        let at=u64::from_le_bytes(take(&mut rest)?);let len=u32::from_le_bytes(take(&mut rest)?);
        if stage as usize>=STAGES.len() {return None;}
        shaders.insert(key,(stage,at,len));
    }
    rest.is_empty().then_some(Index {recipes,shaders})
}
pub(super) fn load(dir: &Path) -> Arc<Index> {
    static LAST: Mutex<Option<(PathBuf,[u8;32],Arc<Index>)>>=Mutex::new(None);
    let signature=stamp(dir).ok();
    let mut last=LAST.lock().unwrap_or_else(|e|e.into_inner());
    if let (Some(want),Some((path,old,index)))=(signature,last.as_ref()) {
        if path==dir && old==&want {return index.clone();}
    }
    let path=dir.join("recipe-index-v1.bin");
    let cached=signature.and_then(|sig|std::fs::read(&path).ok().and_then(|b|decode(&b,&sig)));
    let index=Arc::new(cached.unwrap_or_else(|| {
        let mut shaders=HashMap::new();walk_shaders(dir,|stage,key,at,len|{shaders.insert(key,(stage,at,len));});
        let mut recipes=Vec::new();let mut at=4;
        walk_pipelines(dir,|_,entry| {
            let key=entry.get(..16).and_then(|b|b.try_into().ok()).unwrap_or([0;16]);
            recipes.push(Recipe{key,at,len:entry.len() as u32});
            at+=4+entry.len() as u64;
        });
        let index=Index{recipes,shaders};
        if let Some(sig)=signature.filter(|sig|stamp(dir).ok().as_ref()==Some(sig)) {
            let tmp=path.with_extension(format!("tmp-{}",std::process::id()));
            if std::fs::write(&tmp,encode(&index,&sig)).is_ok() {
                let _=std::fs::rename(&tmp,&path);let _=std::fs::remove_file(&tmp);
            }
        }
        index
    }));
    if let Some(sig)=signature {*last=Some((dir.to_path_buf(),sig,index.clone()));}
    index
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn offsets_survive_roundtrip_but_corruption_and_new_corpus_do_not() {
        let x=Index{recipes:vec![Recipe{key:[7;16],at:4,len:90}],shaders:HashMap::from([([3;32],(5,37,123))])};
        let mut bytes=encode(&x,&[1;32]);let read=decode(&bytes,&[1;32]).unwrap();
        assert_eq!(read.recipes[0].at,4);assert_eq!(read.shaders[&[3;32]],(5,37,123));
        assert!(decode(&bytes,&[2;32]).is_none());bytes[50]^=1;assert!(decode(&bytes,&[1;32]).is_none());
        assert!(decode(&bytes[..40],&[1;32]).is_none());
    }
    #[test] fn append_invalidates_the_index_and_direct_offsets_name_the_right_recipe() {
        let dir=tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SHADERS),[]).unwrap();
        let mut record=16u32.to_le_bytes().to_vec();record.extend([8;16]);
        std::fs::write(dir.path().join(PIPELINES),&record).unwrap();
        assert_eq!(load(dir.path()).recipes[0].key,[8;16]);
        record.extend(16u32.to_le_bytes());record.extend([9;16]);
        std::fs::write(dir.path().join(PIPELINES),record).unwrap();
        let second=load(dir.path());assert_eq!(second.recipes.len(),2);assert_eq!(second.recipes[1].at,24);
    }
}
