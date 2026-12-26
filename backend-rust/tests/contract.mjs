// Run against a disposable backend only. Both Node and Rust expose the same API.
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
const base = process.env.AWANKU_TEST_URL || 'http://127.0.0.1:3000';
const pwd = randomUUID();
let token = '';
async function req(path, method = 'GET', body, expected = 200, auth = token) {
  const headers = auth ? { Authorization: 'Bearer ' + auth } : {};
  if (body !== undefined && !(body instanceof FormData)) {
    headers['Content-Type'] = 'application/json';
    body = JSON.stringify(body);
  }
  const response = await fetch(base + '/api' + path, {method, headers, body});
  const data = await response.json();
  assert.equal(response.status, expected, JSON.stringify(data));
  return data;
}
await req('/workspace', 'GET', undefined, 401, '');
const email = randomUUID() + '@example.invalid';
const reg = await req('/auth/register','POST',{name:'Test Account',email,password:pwd},201,'');
token = reg.token;
assert.ok(!('passwordHash' in reg.user));
assert.equal((await req('/auth/me')).user.id, reg.user.id);
const { folder } = await req('/folders','POST',{name:'Test folder',parentId:null},201);
const { file } = await req('/files/note','POST',{name:'Catatan',content:'Halo',folderId:folder.id},201);
const form = new FormData();
form.append('folderId',folder.id);
form.append('files',new Blob(['Data uji'],{type:'text/plain'}),'uji.txt');
const uploaded = (await req('/files/upload','POST',form,201)).files[0];
const download = await fetch(base+'/api/files/'+uploaded.id+'/content?download=1',{headers:{Authorization:'Bearer '+token}});
assert.equal(await download.text(),'Data uji');
await req('/files/'+file.id+'/rename','PATCH',{name:'Renamed.md'});
await req('/files/'+file.id+'/content','PUT',{content:'Updated'});
assert.equal((await req('/files/'+file.id+'/star','PATCH')).file.starred,true);
const copy = (await req('/files/'+file.id+'/duplicate','POST',undefined,201)).file;
await req('/files/move','POST',{fileIds:[copy.id],targetFolderId:null});
await req('/folders/'+folder.id+'/rename','PATCH',{name:'New folder'});
await req('/folders/'+folder.id+'/move','PATCH',{targetParentId:folder.id},400);
await req('/folders/'+folder.id,'DELETE');
assert.ok((await req('/workspace')).files.find(f=>f.id===file.id).trashedAt);
await req('/folders/'+folder.id+'/restore','POST');
assert.equal((await req('/workspace')).files.find(f=>f.id===file.id).trashedAt,null);
await req('/files/'+copy.id,'DELETE');
await req('/files/'+copy.id+'/restore','POST');
const second = await req('/auth/register','POST',{name:'Second Account',email:randomUUID()+'@example.invalid',password:pwd},201,'');
await req('/files/'+file.id+'/rename','PATCH',{name:'stolen'},400,second.token);
const denied = await fetch(base+'/api/files/'+file.id+'/content',{headers:{Authorization:'Bearer '+second.token}});
assert.equal(denied.status,404);
await req('/storage/sync','POST');
await req('/files/'+copy.id,'DELETE');
await req('/trash/empty','POST');
assert.ok(!(await req('/workspace')).files.some(f=>f.id===copy.id));
await req('/auth/profile','PATCH',{name:'Renamed Account'});
await req('/auth/password','PATCH',{currentPassword:pwd,newPassword:pwd+'-new'});
await req('/auth/logout','POST');
await req('/auth/me','GET',undefined,401);
await req('/auth/login','POST',{email,password:pwd},401,'');
await req('/auth/login','POST',{email,password:pwd+'-new'},200,'');
console.log('HTTP contract passed');
