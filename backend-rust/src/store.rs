use anyhow::{anyhow, bail, ensure, Context, Result};
use chrono::{SecondsFormat, Utc};
use fs2::FileExt;
use rand::{rngs::OsRng, RngCore};
use scrypt::{scrypt, Params};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashSet, fs, io::{self, Write}, path::{Path, PathBuf}};
use subtle::ConstantTimeEq;
use tempfile::NamedTempFile;
use uuid::Uuid;

const DEMO: &str = "usr-nadia-demo";
const QUOTA: u64 = 10 * 1024 * 1024 * 1024;
const FOLDER_NOT_FOUND: &str = "Folder tidak ditemukan.";
const FILE_NOT_FOUND: &str = "File tidak ditemukan.";

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct User {
    id: String, name: String, email: String, avatar_url: Option<String>, created_at: String,
    password_hash: String, password_salt: String,
}
impl User {
    fn public(&self) -> Value {
        json!({"id":self.id,"name":self.name,"email":self.email,"avatarUrl":self.avatar_url,"createdAt":self.created_at})
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Session { token: String, user_id: String, created_at: String }
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Folder {
    id: String, user_id: String, name: String, parent_id: Option<String>, color: String,
    created_at: String, updated_at: String, trashed_at: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    id: String, user_id: String, name: String, folder_id: Option<String>, mime_type: String,
    size: u64, relative_disk_path: String, starred: bool, created_at: String,
    updated_at: String, trashed_at: Option<String>,
}
#[derive(Default, Serialize, Deserialize)]
struct Database { users: Vec<User>, sessions: Vec<Session>, folders: Vec<Folder>, files: Vec<Entry> }
pub(crate) struct Store {
    root: PathBuf, db: Database, demo_enabled: bool,
    // Held for the lifetime of the Rust backend; never run the legacy server concurrently.
    _lock: fs::File,
}
pub(crate) struct Upload {
    pub name: String, pub mime: String, pub temp: NamedTempFile,
}
pub(crate) struct Content {
    pub name: String, pub mime: String, pub file: fs::File,
}
fn now() -> String { Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true) }
fn id(prefix: &str) -> String { format!("{prefix}-{}", Uuid::new_v4()) }
fn random_hex(n: usize) -> String {
    let mut bytes = vec![0; n];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}
fn hash(password: &str, salt: &str) -> Result<String> {
    // Node crypto.scryptSync(password, salt, 64) uses N=16384,r=8,p=1, raw UTF-8 salt.
    let params = Params::new(14, 8, 1, 64).map_err(|_| anyhow!("Scrypt parameters invalid"))?;
    let mut out = [0; 64];
    scrypt(password.as_bytes(), salt.as_bytes(), &params, &mut out).map_err(|_| anyhow!("Scrypt failed"))?;
    Ok(hex::encode(out))
}
fn verifies(user: &User, password: &str) -> Result<bool> {
    let actual = hash(password, &user.password_salt)?;
    Ok(bool::from(actual.as_bytes().ct_eq(user.password_hash.as_bytes())))
}
fn valid_email(email: &str) -> bool {
    let Some((left, right)) = email.split_once('@') else { return false };
    !left.is_empty() && right.split_once('.').is_some_and(|(a,b)| !a.is_empty() && !b.is_empty())
        && !right.contains('@') && !email.chars().any(char::is_whitespace)
}
fn name(raw: &str) -> Result<String> {
    let cleaned: String = raw.chars().filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c)).collect();
    let clean = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    ensure!(!clean.is_empty() && clean != "." && clean != ".." && !clean.eq_ignore_ascii_case(".trash"), "Nama tidak valid untuk sistem file.");
    ensure!(clean.chars().count() <= 80, "Nama maksimal 80 karakter.");
    Ok(clean)
}
fn component(s: &str) -> Result<()> {
    ensure!(!s.is_empty() && s != "." && s != ".." && !s.contains(['/', '\\', '\0', ':']), "Path tidak valid.");
    Ok(())
}
fn safe_join(base: &Path, part: &str) -> Result<PathBuf> {
    component(part)?;
    let p = base.join(part);
    match fs::symlink_metadata(&p) {
        Ok(m) => ensure!(!m.file_type().is_symlink(), "Symbolic link tidak diizinkan."),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    Ok(p)
}
fn move_entry(from: &Path, to: &Path) -> Result<()> {
    if from == to { return Ok(()) }
    ensure!(!to.exists(), "Lokasi tujuan sudah ada.");
    fs::rename(from, to)?;
    Ok(())
}
fn remove_file(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}
fn write_atomic(path: &Path, contents: &[u8]) -> Result<()> {
    let dir = path.parent().context("invalid file path")?;
    let mut temp = NamedTempFile::new_in(dir)?;
    temp.write_all(contents)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}
fn str_field<'a>(body: &'a Value, key: &str) -> &'a str { body.get(key).and_then(Value::as_str).unwrap_or_default() }
fn opt_field(body: &Value, key: &str) -> Option<String> {
    body.get(key).and_then(Value::as_str).filter(|s|!s.is_empty()).map(str::to_owned)
}
fn ids(body: &Value) -> Vec<String> {
    body.get("fileIds").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

impl Store {
    pub(crate) fn open(root: &Path, demo: Option<(String,String)>) -> Result<Self> {
        fs::create_dir_all(root)?;
        let root = root.canonicalize()?;
        fs::create_dir_all(safe_join(&root, "vault")?)?;
        let lock = fs::OpenOptions::new().create(true).truncate(false).read(true).write(true)
            .open(safe_join(&root, ".rust-backend.lock")?)?;
        lock.try_lock_exclusive().context("storage is locked by another Rust process")?;
        let path = safe_join(&root, "db.json")?;
        let db = match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).context("db.json invalid; refusing to overwrite existing data")?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Database::default(),
            Err(e) => return Err(e.into()),
        };
        let mut store = Self { root, db, demo_enabled: demo.is_some(), _lock: lock };
        if let Some((email,password)) = demo {
            let email = email.trim().to_lowercase();
            ensure!(valid_email(&email) && password.trim().chars().count() >= 12, "Konfigurasi demo tidak valid.");
            ensure!(!store.db.users.iter().any(|u| u.id != DEMO && u.email.eq_ignore_ascii_case(&email)), "Email demo bertabrakan.");
            if let Some(u) = store.db.users.iter_mut().find(|u|u.id==DEMO) {
                if u.email != email || !verifies(u,&password)? {
                    u.email = email; u.password_salt = random_hex(16); u.password_hash=hash(&password,&u.password_salt)?;
                    store.db.sessions.retain(|s|s.user_id!=DEMO);
                }
            } else {
                let salt=random_hex(16);
                store.db.users.push(User{id:DEMO.into(),name:"Nadia Kusuma".into(),email,avatar_url:None,created_at:now(),password_hash:hash(&password,&salt)?,password_salt:salt});
                store.create_folder(DEMO,"Dokumen Pribadi",None,"blue")?;
            }
            store.vault(DEMO)?;
            store.save()?;
        } else if store.db.sessions.iter().any(|s| s.user_id==DEMO) {
            store.db.sessions.retain(|s|s.user_id!=DEMO);
            store.save()?;
        }
        Ok(store)
    }
    fn save(&self) -> Result<()> {
        write_atomic(&safe_join(&self.root,"db.json")?, &serde_json::to_vec_pretty(&self.db)?)
    }
    fn vault(&self,u:&str) -> Result<PathBuf> {
        let path=safe_join(&safe_join(&self.root,"vault")?,u)?;
        fs::create_dir_all(&path)?;
        fs::create_dir_all(safe_join(&path,".trash")?)?;
        Ok(path)
    }
    fn folder_index(&self,u:&str,id:&str,trashed:Option<bool>) -> Result<usize> {
        self.db.folders.iter().position(|f|f.user_id==u && f.id==id && trashed.is_none_or(|t|t==f.trashed_at.is_some())).context(FOLDER_NOT_FOUND)
    }
    fn file_index(&self,u:&str,id:&str,trashed:Option<bool>) -> Result<usize> {
        self.db.files.iter().position(|f|f.user_id==u && f.id==id && trashed.is_none_or(|t|t==f.trashed_at.is_some())).context(FILE_NOT_FOUND)
    }
    fn folder_path(&self,u:&str,folder:Option<&str>) -> Result<PathBuf> {
        let mut cursor=folder.map(str::to_owned);
        let mut parts=Vec::new(); let mut visited=HashSet::new();
        while let Some(fid)=cursor {
            ensure!(visited.insert(fid.clone()),"Siklus folder tidak valid.");
            let f=&self.db.folders[self.folder_index(u,&fid,None)?];
            ensure!(!f.name.eq_ignore_ascii_case(".trash"), "Folder internal tidak boleh diakses.");
            parts.push(f.name.clone()); cursor=f.parent_id.clone();
        }
        let mut p=self.vault(u)?;
        for part in parts.iter().rev() { p=safe_join(&p,part)?; }
        Ok(p)
    }
    fn active_parent(&self,u:&str,parent:Option<&str>) -> Result<()> {
        if let Some(p)=parent { self.folder_index(u,p,Some(false))?; }
        Ok(())
    }
    fn file_path(&self,f:&Entry) -> Result<PathBuf> {
        if f.trashed_at.is_some() {
            return safe_join(&safe_join(&self.vault(&f.user_id)?,".trash")?,&format!("{}_{}",f.id,f.name));
        }
        safe_join(&self.folder_path(&f.user_id,f.folder_id.as_deref())?,&f.name)
    }
    fn relative(&self,f:&Entry) -> Result<String> {
        let dir=self.folder_path(&f.user_id,f.folder_id.as_deref())?;
        let p=safe_join(&dir,&f.name)?;
        Ok(p.strip_prefix(self.vault(&f.user_id)?)?.to_string_lossy().replace('\\',"/"))
    }
    fn refresh_paths(&mut self,u:&str) -> Result<()> {
        for i in 0..self.db.files.len() {
            let f=&self.db.files[i];
            if f.user_id==u && f.trashed_at.is_none() { self.db.files[i].relative_disk_path=self.relative(f)?; }
        }
        Ok(())
    }
    fn descendants(&self,u:&str,root:&str) -> HashSet<String> {
        let mut found=HashSet::from([root.to_owned()]);
        loop {
            let old=found.len();
            for f in &self.db.folders {
                if f.user_id==u && f.parent_id.as_ref().is_some_and(|p|found.contains(p)) { found.insert(f.id.clone()); }
            }
            if old==found.len() { return found; }
        }
    }
    fn name_exists(&self,u:&str,p:Option<&str>,n:&str,skip:&str) -> bool {
        let n=n.to_lowercase();
        self.db.folders.iter().any(|f|f.user_id==u && f.id!=skip && f.trashed_at.is_none() && f.parent_id.as_deref()==p && f.name.to_lowercase()==n)
        || self.db.files.iter().any(|f|f.user_id==u && f.id!=skip && f.trashed_at.is_none() && f.folder_id.as_deref()==p && f.name.to_lowercase()==n)
    }
    fn unique(&self,u:&str,p:Option<&str>,desired:&str) -> Result<String> {
        let clean=name(desired).unwrap_or_else(|_|"berkas-tanpa-nama".into());
        let dir=self.folder_path(u,p)?;
        if !self.name_exists(u,p,&clean,"") && !safe_join(&dir,&clean)?.exists() { return Ok(clean); }
        let path=Path::new(&clean);
        let stem=path.file_stem().and_then(|s|s.to_str()).unwrap_or("berkas");
        let ext=path.extension().and_then(|s|s.to_str()).map(|s|format!(".{s}")).unwrap_or_default();
        for i in 2..=100000 {
            let candidate=format!("{stem} ({i}){ext}");
            if !self.name_exists(u,p,&candidate,"") && !safe_join(&dir,&candidate)?.exists() { return Ok(candidate); }
        }
        bail!("Tidak tersedia nama unik.")
    }
    fn session(&mut self,u:&User) -> Result<Value> {
        let token=random_hex(32);
        self.db.sessions.push(Session{token:token.clone(),user_id:u.id.clone(),created_at:now()});
        self.save()?;
        Ok(json!({"user":u.public(),"token":token}))
    }
    pub(crate) fn register(&mut self,b:&Value) -> Result<Value> {
        let n=str_field(b,"name").trim(); let email=str_field(b,"email").trim().to_lowercase(); let p=str_field(b,"password");
        ensure!(n.chars().count()>=2,"Nama lengkap minimal 2 karakter.");
        ensure!(valid_email(&email),"Format alamat email tidak valid.");
        ensure!(p.chars().count()>=6,"Kata sandi minimal 6 karakter.");
        ensure!(!self.db.users.iter().any(|u|u.email.eq_ignore_ascii_case(&email)),"Alamat email sudah terdaftar. Silakan masuk.");
        let salt=random_hex(16);
        let u=User{id:id("usr"),name:n.into(),email,avatar_url:None,created_at:now(),password_hash:hash(p,&salt)?,password_salt:salt};
        self.vault(&u.id)?;
        self.db.users.push(u.clone());
        self.create_folder(&u.id,"Dokumen Pribadi",None,"blue")?;
        self.session(&u)
    }
    pub(crate) fn login(&mut self,b:&Value) -> Result<Value> {
        let email=str_field(b,"email").trim().to_lowercase();
        let u=self.db.users.iter().find(|u|u.email.to_lowercase()==email && (u.id!=DEMO || self.demo_enabled)).cloned().context("Email atau kata sandi tidak sesuai.")?;
        ensure!(verifies(&u,str_field(b,"password"))?,"Email atau kata sandi tidak sesuai.");
        self.session(&u)
    }
    pub(crate) fn authenticate(&self,token:&str) -> Option<String> {
        let session=self.db.sessions.iter().find(|s|s.token==token)?;
        self.db.users.iter().find(|u|u.id==session.user_id && (u.id!=DEMO || self.demo_enabled)).map(|u|u.id.clone())
    }
    fn workspace(&self,u:&str) -> Result<Value> {
        let files:Vec<_>=self.db.files.iter().filter(|f|f.user_id==u).collect();
        let folders:Vec<_>=self.db.folders.iter().filter(|f|f.user_id==u).collect();
        let used:u64=files.iter().filter(|f|f.trashed_at.is_none()).map(|f|f.size).sum();
        let trash:u64=files.iter().filter(|f|f.trashed_at.is_some()).map(|f|f.size).sum();
        let vault=self.vault(u)?;
        let display=std::env::current_dir().ok().and_then(|cwd|vault.strip_prefix(cwd).ok().map(Path::to_path_buf)).unwrap_or(vault);
        Ok(json!({"folders":folders,"files":files,"storage":{
            "storageRootDisplay":self.root,"userVaultDisplay":display,"usedBytes":used,"trashBytes":trash,"quotaBytes":QUOTA,
            "diskFreeBytes":fs2::available_space(&self.root).ok(),"diskTotalBytes":fs2::total_space(&self.root).ok(),
            "totalFiles":files.iter().filter(|f|f.trashed_at.is_none()).count(),"totalFolders":folders.iter().filter(|f|f.trashed_at.is_none()).count()
        }}))
    }
    fn create_folder(&mut self,u:&str,n:&str,p:Option<String>,color:&str) -> Result<Folder> {
        self.active_parent(u,p.as_deref())?; let n=name(n)?;
        ensure!(!self.name_exists(u,p.as_deref(),&n,""),"Nama yang sama sudah ada di folder ini.");
        let path=safe_join(&self.folder_path(u,p.as_deref())?,&n)?;
        fs::create_dir(&path)?;
        let ts=now(); let f=Folder{id:id("fld"),user_id:u.into(),name:n,parent_id:p,color:color.into(),created_at:ts.clone(),updated_at:ts,trashed_at:None};
        self.db.folders.push(f.clone()); self.save()?; Ok(f)
    }
    fn change_folder(&mut self,u:&str,fid:&str,b:&Value,rename:bool) -> Result<Folder> {
        let i=self.folder_index(u,fid,Some(false))?; let mut next=self.db.folders[i].clone();
        let old=self.folder_path(u,Some(fid))?;
        if rename {
            next.name=name(str_field(b,"name"))?;
            let c=str_field(b,"color"); if ["blue","slate","emerald","amber","rose"].contains(&c) {next.color=c.into();}
        } else {
            let p=opt_field(b,"targetParentId");
            self.active_parent(u,p.as_deref())?;
            ensure!(!p.as_ref().is_some_and(|p|self.descendants(u,fid).contains(p)),"Tidak dapat memindahkan folder ke lokasi tersebut.");
            next.parent_id=p;
        }
        ensure!(!self.name_exists(u,next.parent_id.as_deref(),&next.name,fid),"Nama yang sama sudah ada di folder ini.");
        let new=safe_join(&self.folder_path(u,next.parent_id.as_deref())?,&next.name)?;
        move_entry(&old,&new)?; next.updated_at=now(); self.db.folders[i]=next.clone();
        self.refresh_paths(u)?; self.save()?; Ok(next)
    }
    fn new_file(&mut self,u:&str,p:Option<String>,n:&str,mime:&str,temp:NamedTempFile) -> Result<Entry> {
        self.active_parent(u,p.as_deref())?; let n=self.unique(u,p.as_deref(),n)?;
        let dir=self.folder_path(u,p.as_deref())?; let path=safe_join(&dir,&n)?;
        let size=temp.as_file().metadata()?.len();
        // The temp file sits beside storage and is copied to an exclusive destination.
        let mut dest=fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
        let result=(|| -> Result<()> {io::copy(&mut temp.reopen()?,&mut dest)?;dest.sync_all()?;Ok(())})();
        drop(dest); if let Err(e)=result {let _=fs::remove_file(&path);return Err(e);}
        let ts=now();let mut f=Entry{id:id("fil"),user_id:u.into(),name:n,folder_id:p,mime_type:mime.into(),size,relative_disk_path:String::new(),starred:false,created_at:ts.clone(),updated_at:ts,trashed_at:None};
        f.relative_disk_path=self.relative(&f)?; self.db.files.push(f.clone());self.save()?;Ok(f)
    }
    pub(crate) fn upload(&mut self,u:&str,parent:Option<String>,uploads:Vec<Upload>) -> Result<Value> {
        ensure!(!uploads.is_empty(),"Tidak ada file yang dipilih untuk diunggah.");
        let mut files=Vec::new();
        for item in uploads { files.push(self.new_file(u,parent.clone(),&item.name,&item.mime,item.temp)?); }
        Ok(json!({"files":files}))
    }
    fn note(&mut self,u:&str,b:&Value) -> Result<Entry> {
        let mut n=name(str_field(b,"name"))?;
        if Path::new(&n).extension().is_none(){n.push_str(".md");}
        let mime=if n.ends_with(".json") {"application/json"} else if n.ends_with(".txt") {"text/plain"} else {"text/markdown"};
        let mut temp=NamedTempFile::new_in(&self.root)?;temp.write_all(str_field(b,"content").as_bytes())?;
        self.new_file(u,opt_field(b,"folderId"),&n,mime,temp)
    }
    fn change_file(&mut self,u:&str,fid:&str,b:&Value,op:&str) -> Result<Entry> {
        let i=self.file_index(u,fid,Some(false))?;let mut f=self.db.files[i].clone();
        let old=self.file_path(&f)?;
        match op {
            "rename"=>{f.name=name(str_field(b,"name"))?;ensure!(!self.name_exists(u,f.folder_id.as_deref(),&f.name,fid),"Nama yang sama sudah ada di folder ini.");move_entry(&old,&self.file_path(&f)?)?;f.updated_at=now();}
            "content"=>{let bytes=str_field(b,"content").as_bytes();write_atomic(&old,bytes)?;f.size=bytes.len() as u64;f.updated_at=now();}
            "star"=>f.starred=!f.starred,
            "duplicate"=>{let mut temp=NamedTempFile::new_in(&self.root)?;io::copy(&mut fs::File::open(old)?,&mut temp)?;return self.new_file(u,f.folder_id,&f.name,&f.mime_type,temp);}
            _=>bail!("Operasi tidak dikenal."),
        }
        f.relative_disk_path=self.relative(&f)?;self.db.files[i]=f.clone();self.save()?;Ok(f)
    }
    fn move_files(&mut self,u:&str,b:&Value) -> Result<Vec<Entry>> {
        let selected=ids(b);ensure!(!selected.is_empty(),"Pilih minimal satu file untuk dipindahkan.");
        let p=opt_field(b,"targetFolderId");self.active_parent(u,p.as_deref())?;
        let mut out=Vec::new();
        for fid in selected {
            let Ok(i)=self.file_index(u,&fid,Some(false)) else {continue};
            let mut f=self.db.files[i].clone();if f.folder_id==p{continue;}
            let old=self.file_path(&f)?;f.name=self.unique(u,p.as_deref(),&f.name)?;f.folder_id=p.clone();f.updated_at=now();
            move_entry(&old,&self.file_path(&f)?)?;f.relative_disk_path=self.relative(&f)?;
            self.db.files[i]=f.clone();self.save()?;out.push(f);
        }
        Ok(out)
    }
    fn trash_file(&mut self,u:&str,fid:&str) -> Result<()> {
        let Ok(i)=self.file_index(u,fid,Some(false)) else {return Ok(())};
        let mut f=self.db.files[i].clone();let old=self.file_path(&f)?;f.trashed_at=Some(now());
        move_entry(&old,&self.file_path(&f)?)?;self.db.files[i]=f;self.save()
    }
    fn restore_file(&mut self,u:&str,fid:&str) -> Result<Entry> {
        let i=self.file_index(u,fid,Some(true))?;let mut f=self.db.files[i].clone();let old=self.file_path(&f)?;
        if self.active_parent(u,f.folder_id.as_deref()).is_err(){f.folder_id=None;}
        f.name=self.unique(u,f.folder_id.as_deref(),&f.name)?;f.trashed_at=None;f.updated_at=now();
        move_entry(&old,&self.file_path(&f)?)?;f.relative_disk_path=self.relative(&f)?;
        self.db.files[i]=f.clone();self.save()?;Ok(f)
    }
    fn delete_file(&mut self,u:&str,fid:&str) -> Result<()> {
        let i=self.file_index(u,fid,None)?;remove_file(&self.file_path(&self.db.files[i])?)?;
        self.db.files.remove(i);self.save()
    }
    fn folder_action(&mut self,u:&str,fid:&str,op:&str) -> Result<Value> {
        let i=self.folder_index(u,fid,None)?;let mut folder=self.db.folders[i].clone();
        let subtree=self.descendants(u,fid);
        let files:Vec<String>=self.db.files.iter().filter(|f|f.user_id==u && f.folder_id.as_ref().is_some_and(|p|subtree.contains(p))).map(|f|f.id.clone()).collect();
        match op {
            "trash" | "delete"=>{
                if op=="trash" {ensure!(folder.trashed_at.is_none(),FOLDER_NOT_FOUND);}
                let mut dirs:Vec<PathBuf>=self.db.folders.iter().filter(|f|f.user_id==u && subtree.contains(&f.id)&& f.trashed_at.is_none()).map(|f|self.folder_path(u,Some(&f.id))).collect::<Result<_>>()?;
                dirs.sort_by_key(|p|std::cmp::Reverse(p.components().count()));
                for f in files {if op=="trash"{self.trash_file(u,&f)?;}else{self.delete_file(u,&f)?;}}
                // Never recursively delete untracked disk contents. Non-empty directories remain.
                for dir in dirs {match fs::remove_dir(dir){Ok(())=>(),Err(e) if matches!(e.kind(),io::ErrorKind::NotFound|io::ErrorKind::DirectoryNotEmpty)=>(),Err(e)=>return Err(e.into())}}
                if op=="trash" {for f in &mut self.db.folders {if f.user_id==u && subtree.contains(&f.id)&&f.trashed_at.is_none(){f.trashed_at=Some(now());}}}
                else{self.db.folders.retain(|f|!(f.user_id==u&&subtree.contains(&f.id)));}
                self.save()?;Ok(json!({"ok":true}))
            }
            "restore"=>{
                ensure!(folder.trashed_at.is_some(), "Folder di sampah tidak ditemukan.");
                if self.active_parent(u,folder.parent_id.as_deref()).is_err(){folder.parent_id=None;}
                folder.name=self.unique(u,folder.parent_id.as_deref(),&folder.name)?;
                self.db.folders[i]=folder;
                for f in &mut self.db.folders {if f.user_id==u&&subtree.contains(&f.id){f.trashed_at=None;f.updated_at=now();}}
                for fid in &subtree {fs::create_dir_all(self.folder_path(u,Some(fid))?)?;}
                self.save()?;
                for fid in files{if self.file_index(u,&fid,Some(true)).is_ok(){self.restore_file(u,&fid)?;}}
                Ok(json!({"folder":self.db.folders[i]}))
            }
            _=>bail!("Operasi folder tidak dikenal."),
        }
    }
    fn sync(&mut self,u:&str) -> Result<Value> {
        let mut removed=0;let mut updated=0;
        for i in (0..self.db.files.len()).rev(){
            let f=&self.db.files[i];if f.user_id!=u||f.trashed_at.is_some(){continue;}
            match fs::metadata(self.file_path(f)?) {
                Ok(m) if m.is_file()=>{if m.len()!=f.size{self.db.files[i].size=m.len();self.db.files[i].updated_at=now();updated+=1;}}
                Err(e) if e.kind()!=io::ErrorKind::NotFound=>return Err(e.into()),
                _=>{self.db.files.remove(i);removed+=1;}
            }
        }
        let (mut added_folders,mut added_files)=(0,0);let mut pending=vec![(self.vault(u)?,None::<String>)];
        while let Some((path,parent))=pending.pop(){
            for entry in fs::read_dir(path)? {
                let entry=entry?;let n=entry.file_name().to_string_lossy().into_owned();if n.starts_with('.')||component(&n).is_err(){continue;}
                let ty=entry.file_type()?;if ty.is_symlink(){continue;}
                let ts=now();
                if ty.is_dir(){
                    let existing=self.db.folders.iter().find(|f|f.user_id==u&&f.trashed_at.is_none()&&f.parent_id==parent&&f.name==n).map(|f|f.id.clone());
                    let fid=if let Some(fid)=existing{fid}else{let fid=id("fld");self.db.folders.push(Folder{id:fid.clone(),user_id:u.into(),name:n,parent_id:parent.clone(),color:"slate".into(),created_at:ts.clone(),updated_at:ts,trashed_at:None});added_folders+=1;fid};
                    pending.push((entry.path(),Some(fid)));
                }else if ty.is_file()&&!self.db.files.iter().any(|f|f.user_id==u&&f.trashed_at.is_none()&&f.folder_id==parent&&f.name==n){
                    let mime=mime_guess::from_path(&n).first_or_octet_stream().to_string();
                    let mut f=Entry{id:id("fil"),user_id:u.into(),name:n,folder_id:parent.clone(),mime_type:mime,size:entry.metadata()?.len(),relative_disk_path:String::new(),starred:false,created_at:ts.clone(),updated_at:ts,trashed_at:None};
                    f.relative_disk_path=self.relative(&f)?;self.db.files.push(f);added_files+=1;
                }
            }
        }
        self.save()?;let mut workspace=self.workspace(u)?;
        workspace["summary"]=json!({"addedFolders":added_folders,"addedFiles":added_files,"updatedFiles":updated,"removedMissing":removed});Ok(workspace)
    }
    pub(crate) fn content(&self,u:&str,fid:&str) -> Result<Content> {
        let f=&self.db.files[self.file_index(u,fid,None)?];
        let file=fs::File::open(self.file_path(f)?)?;
        ensure!(file.metadata()?.is_file(),"Berkas fisik tidak ditemukan.");
        Ok(Content{name:f.name.clone(),mime:f.mime_type.clone(),file})
    }
    pub(crate) fn dispatch(&mut self,u:&str,token:&str,method:&str,path:&[&str],b:&Value,permanent:bool)->Result<Value>{
        match (method,path) {
            ("GET",["auth","me"])=>Ok(json!({"user":self.db.users.iter().find(|a|a.id==u).context("Pengguna tidak ditemukan.")?.public()})),
            ("POST",["auth","logout"])=>{self.db.sessions.retain(|s|s.token!=token);self.save()?;Ok(json!({"ok":true}))}
            ("PATCH",["auth","profile"])=>{let n=str_field(b,"name").trim();ensure!((2..=60).contains(&n.chars().count()),"Nama lengkap harus antara 2 hingga 60 karakter.");
                let user=self.db.users.iter_mut().find(|a|a.id==u).context("Pengguna tidak ditemukan.")?;user.name=n.into();let result=user.public();self.save()?;Ok(json!({"user":result}))}
            ("PATCH",["auth","password"])=>{ensure!(u!=DEMO,"Kata sandi akun demo dikelola melalui konfigurasi server.");let user=self.db.users.iter_mut().find(|a|a.id==u).context("Pengguna tidak ditemukan.")?;
                ensure!(verifies(user,str_field(b,"currentPassword"))?,"Kata sandi saat ini tidak sesuai.");let p=str_field(b,"newPassword");ensure!(p.chars().count()>=6,"Kata sandi baru minimal 6 karakter.");let salt=random_hex(16);user.password_hash=hash(p,&salt)?;user.password_salt=salt;self.save()?;Ok(json!({"ok":true}))}
            ("GET",["workspace"])=>self.workspace(u),
            ("POST",["storage","sync"])=>self.sync(u),
            ("POST",["folders"])=>Ok(json!({"folder":self.create_folder(u,str_field(b,"name"),opt_field(b,"parentId"),b.get("color").and_then(Value::as_str).unwrap_or("blue"))?})),
            ("PATCH",["folders",fid,"rename"])=>Ok(json!({"folder":self.change_folder(u,fid,b,true)?})),
            ("PATCH",["folders",fid,"move"])=>Ok(json!({"folder":self.change_folder(u,fid,b,false)?})),
            ("DELETE",["folders",fid])=>self.folder_action(u,fid,if permanent{"delete"}else{"trash"}),
            ("POST",["folders",fid,"restore"])=>self.folder_action(u,fid,"restore"),
            ("POST",["files","note"])=>Ok(json!({"file":self.note(u,b)?})),
            ("PATCH",["files",fid,"rename"])=>Ok(json!({"file":self.change_file(u,fid,b,"rename")?})),
            ("PUT",["files",fid,"content"])=>Ok(json!({"file":self.change_file(u,fid,b,"content")?})),
            ("POST",["files",fid,"duplicate"])=>Ok(json!({"file":self.change_file(u,fid,b,"duplicate")?})),
            ("PATCH",["files",fid,"star"])=>Ok(json!({"file":self.change_file(u,fid,b,"star")?})),
            ("POST",["files","move"])=>Ok(json!({"files":self.move_files(u,b)?})),
            ("POST",["files","trash"])=>{for fid in ids(b){self.trash_file(u,&fid)?;}Ok(json!({"ok":true}))}
            ("POST",["files",fid,"restore"])=>Ok(json!({"file":self.restore_file(u,fid)?})),
            ("DELETE",["files",fid])=>{if permanent{self.delete_file(u,fid)?;}else{self.trash_file(u,fid)?;}Ok(json!({"ok":true}))}
            ("POST",["trash","empty"])=>{let selected:Vec<_>=self.db.files.iter().filter(|f|f.user_id==u&&f.trashed_at.is_some()).map(|f|f.id.clone()).collect();for fid in selected{self.delete_file(u,&fid)?;}
                self.db.folders.retain(|f|!(f.user_id==u&&f.trashed_at.is_some()));self.save()?;Ok(json!({"ok":true}))}
            _=>bail!("Endpoint tidak ditemukan."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compatible_scrypt() -> Result<()> {
        // Generated using Node crypto.scryptSync("test", "salt", 64).
        let expected="72f47a5f6bcb1b96a9d77b2c2f1463395d4a3a325fada6290fc0fef7bcddb58eb46e36a0d944613790c2e7bc9ea0e8447b9c4b493734c43526a14963e4a56bdc";
        assert_eq!(hash("test","salt")?,expected);
        assert_eq!(hash("test","salt")?.len(),128);
        Ok(())
    }
    #[test]
    fn corrupt_metadata_fails_closed() -> Result<()> {
        let dir=tempfile::tempdir()?;fs::write(dir.path().join("db.json"),b"not json")?;
        assert!(Store::open(dir.path(),None).is_err());
        assert_eq!(fs::read(dir.path().join("db.json"))?,b"not json");Ok(())
    }
    #[test]
    fn no_demo_by_default_and_file_isolation() -> Result<()> {
        let dir=tempfile::tempdir()?;let mut store=Store::open(dir.path(),None)?;
        assert!(store.db.users.is_empty());
        let a=store.register(&json!({"name":"User A","email":"a@example.invalid","password":"test-pass"}))?;
        let b=store.register(&json!({"name":"User B","email":"b@example.invalid","password":"test-pass"}))?;
        let uid=a["user"]["id"].as_str().context("id")?;let bid=b["user"]["id"].as_str().context("id")?;
        let f=store.note(uid,&json!({"name":"test","content":"hello"}))?;
        assert!(store.content(bid,&f.id).is_err());assert!(store.content(uid,&f.id).is_ok());Ok(())
    }
}
