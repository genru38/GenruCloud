mod store;

use axum::{
    body::{to_bytes, Body},
    extract::{DefaultBodyLimit, Multipart, Path, Query, State},
    http::{header, HeaderMap, HeaderValue, Method, Request, StatusCode},
    response::{IntoResponse, Response},
    routing::{any, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{env, path::PathBuf, sync::{Arc, Mutex}};
use store::{Store, Upload};
use tempfile::NamedTempFile;
use tokio::{io::AsyncWriteExt, task};
use tokio_util::io::ReaderStream;
use tower_http::services::{ServeDir, ServeFile};

const JSON_LIMIT: usize = 5 * 1024 * 1024;
const FILE_LIMIT: usize = 50 * 1024 * 1024;
const MAX_FILES: usize = 20;
type Shared = Arc<Mutex<Store>>;

#[derive(Default, Deserialize)]
struct Params {
    token: Option<String>,
    permanent: Option<String>,
    download: Option<String>,
}

fn token(headers: &HeaderMap, query: &Params) -> String {
    headers.get(header::AUTHORIZATION).and_then(|h|h.to_str().ok())
        .and_then(|h|h.strip_prefix("Bearer ")).map(str::trim)
        .filter(|s|!s.is_empty()).map(str::to_owned)
        .or_else(||query.token.clone()).unwrap_or_default()
}
fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status,Json(json!({"error":message.into()}))).into_response()
}
fn invalid_session() -> Response {
    error(StatusCode::UNAUTHORIZED,"Sesi tidak valid atau telah berakhir. Silakan masuk kembali.")
}
fn internal() -> Response {
    error(StatusCode::INTERNAL_SERVER_ERROR,"Gagal memproses permintaan.")
}
async fn api(
    State(state): State<Shared>, Path(path): Path<String>, Query(query): Query<Params>,
    request: Request<Body>,
) -> Response {
    let method=request.method().clone();
    let credential=token(request.headers(),&query);
    let is_content=method==Method::GET && path.starts_with("files/") && path.ends_with("/content");
    let is_register=method==Method::POST&&path=="auth/register";
    let is_login=method==Method::POST&&path=="auth/login";
    let body=match to_bytes(request.into_body(),JSON_LIMIT).await{
        Ok(bytes) if bytes.is_empty()=>Value::Null,
        Ok(bytes)=>match serde_json::from_slice(&bytes){Ok(v)=>v,Err(_)=>return error(StatusCode::BAD_REQUEST,"JSON tidak valid.")},
        Err(_)=>return error(StatusCode::PAYLOAD_TOO_LARGE,"Permintaan terlalu besar."),
    };
    // Filesystem I/O and scrypt run on a blocking worker, never an async executor thread.
    let result=task::spawn_blocking(move ||{
        let Ok(mut store)=state.lock() else {return internal()};
        if is_register||is_login{
            let result=if is_register{store.register(&body)}else{store.login(&body)};
            let ok=if is_register{StatusCode::CREATED}else{StatusCode::OK};
            let fail=if is_register{StatusCode::BAD_REQUEST}else{StatusCode::UNAUTHORIZED};
            return match result{Ok(value)=>(ok,Json(value)).into_response(),Err(e)=>error(fail,e.to_string())};
        }
        let Some(user)=store.authenticate(&credential) else {return invalid_session()};
        let segments:Vec<&str>=path.split('/').collect();
        if is_content {
            let ["files",id,"content"]=segments.as_slice() else {return error(StatusCode::NOT_FOUND,"File tidak ditemukan.")};
            return match store.content(&user,id) {
                Ok(content)=>{
                    let kind=if query.download.as_deref()==Some("1"){"attachment"}else{"inline"};
                    let name=percent_encoding::utf8_percent_encode(&content.name,percent_encoding::NON_ALPHANUMERIC);
                    let disposition=format!("{kind}; filename*=UTF-8''{name}");
                    let length=content.file.metadata().ok().map(|m|m.len());
                    let file=tokio::fs::File::from_std(content.file);
                    let mut response=Response::new(Body::from_stream(ReaderStream::new(file)));
                    let h=response.headers_mut();
                    h.insert(header::CONTENT_TYPE,HeaderValue::from_str(&content.mime).unwrap_or(HeaderValue::from_static("application/octet-stream")));
                    if let Ok(v)=HeaderValue::from_str(&disposition){h.insert(header::CONTENT_DISPOSITION,v);}
                    if let Some(n)=length {if let Ok(v)=HeaderValue::from_str(&n.to_string()){h.insert(header::CONTENT_LENGTH,v);}}
                    h.insert(header::X_CONTENT_TYPE_OPTIONS,HeaderValue::from_static("nosniff"));
                    h.insert(header::CONTENT_SECURITY_POLICY,HeaderValue::from_static("sandbox; default-src 'none'"));
                    h.insert(header::CACHE_CONTROL,HeaderValue::from_static("private, no-store"));
                    response
                }
                Err(_)=>error(StatusCode::NOT_FOUND,"File tidak ditemukan."),
            }
        }
        let created=method==Method::POST&&(path=="folders"||path=="files/note"||path.ends_with("/duplicate"));
        match store.dispatch(&user,&credential,method.as_str(),&segments,&body,query.permanent.as_deref()==Some("true")){
            Ok(value)=>(if created{StatusCode::CREATED}else{StatusCode::OK},Json(value)).into_response(),
            Err(e)=>error(if path=="storage/sync"{StatusCode::INTERNAL_SERVER_ERROR}else{StatusCode::BAD_REQUEST},e.to_string()),
        }
    }).await;
    result.unwrap_or_else(|_|internal())
}
async fn upload(
    State(state): State<Shared>, Query(query): Query<Params>, headers: HeaderMap, mut multipart: Multipart,
)->Response {
    let credential=token(&headers,&query);
    let auth_state=state.clone();let auth_token=credential.clone();
    let auth=task::spawn_blocking(move||auth_state.lock().ok().and_then(|s|s.authenticate(&auth_token))).await;
    if !matches!(auth,Ok(Some(_))){return invalid_session()}
    let mut files=Vec::new();let mut parent=None;
    // Stream each field to a temporary file, with a strict independent size limit.
    loop {
        let mut field=match multipart.next_field().await{Ok(Some(f))=>f,Ok(None)=>break,Err(_)=>return error(StatusCode::BAD_REQUEST,"Unggahan tidak valid.")};
        match field.name(){
            Some("folderId")=>{
                let mut bytes=Vec::new();
                loop{match field.chunk().await{Ok(Some(c))=>{if bytes.len()+c.len()>512{return error(StatusCode::BAD_REQUEST,"Folder tidak valid.")}bytes.extend_from_slice(&c)},Ok(None)=>break,Err(_)=>return error(StatusCode::BAD_REQUEST,"Unggahan tidak valid.")}}
                match String::from_utf8(bytes){Ok(s)=>parent=Some(s).filter(|s|!s.is_empty()),Err(_)=>return error(StatusCode::BAD_REQUEST,"Folder tidak valid.")}
            }
            Some("files")=>{
                if files.len()>=MAX_FILES{return error(StatusCode::PAYLOAD_TOO_LARGE,"Maksimal 20 file.")}
                let Some(name)=field.file_name().map(str::to_owned) else{return error(StatusCode::BAD_REQUEST,"Nama file tidak valid.")};
                let mime=field.content_type().unwrap_or("application/octet-stream").to_owned();
                let temp=match NamedTempFile::new(){Ok(t)=>t,Err(_)=>return internal()};
                let writer_file=match temp.reopen(){Ok(f)=>f,Err(_)=>return internal()};
                let mut writer=tokio::fs::File::from_std(writer_file);let mut size=0usize;
                loop {match field.chunk().await{
                    Ok(Some(chunk))=>{size+=chunk.len();if size>FILE_LIMIT{return error(StatusCode::PAYLOAD_TOO_LARGE,"Ukuran file maksimal 50 MB.")}if writer.write_all(&chunk).await.is_err(){return internal();}},
                    Ok(None)=>break,Err(_)=>return error(StatusCode::BAD_REQUEST,"Unggahan tidak valid."),
                }}
                if writer.flush().await.is_err(){return internal()} drop(writer);
                files.push(Upload{name,mime,temp});
            }
            _=>return error(StatusCode::BAD_REQUEST,"Field unggahan tidak dikenal."),
        }
    }
    task::spawn_blocking(move||{
        let Ok(mut s)=state.lock() else{return internal()};
        let Some(u)=s.authenticate(&credential) else{return invalid_session()};
        match s.upload(&u,parent,files){Ok(v)=>(StatusCode::CREATED,Json(v)).into_response(),Err(e)=>error(StatusCode::BAD_REQUEST,e.to_string())}
    }).await.unwrap_or_else(|_|internal())
}
#[tokio::main]
async fn main()->anyhow::Result<()>{
    dotenvy::dotenv().ok();
    let root=PathBuf::from(env::var("STORAGE_ROOT").unwrap_or_else(|_|"storage_data".into()));
    let dist=PathBuf::from(env::var("AWANKU_DIST").unwrap_or_else(|_|"dist".into()));
    let email=env::var("AWANKU_DEMO_EMAIL").unwrap_or_default();let password=env::var("AWANKU_DEMO_PASSWORD").unwrap_or_default();
    let demo=if email.is_empty()&&password.is_empty(){None}else{Some((email,password))};
    let store=Store::open(&root,demo)?;
    let app=Router::new()
        .route("/api/files/upload",post(upload).layer(DefaultBodyLimit::max(MAX_FILES*FILE_LIMIT+1024*1024)))
        .route("/api/{*path}",any(api))
        .fallback_service(ServeDir::new(&dist).not_found_service(ServeFile::new(dist.join("index.html"))))
        .with_state(Arc::new(Mutex::new(store)));
    let address=env::var("AWANKU_BIND").unwrap_or_else(|_|"127.0.0.1:3000".into());
    let listener=tokio::net::TcpListener::bind(&address).await?;
    eprintln!("AwanKu Rust backend listening on {address}");
    axum::serve(listener,app).with_graceful_shutdown(async{let _=tokio::signal::ctrl_c().await;}).await?;
    Ok(())
}
