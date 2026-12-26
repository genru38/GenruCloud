import test from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

// Use only disposable local storage and generated test credentials.
const root = fs.mkdtempSync(path.join(os.tmpdir(), 'awanku-demo-auth-'));
const savedEnv = {
  STORAGE_ROOT: process.env.STORAGE_ROOT,
  AWANKU_DEMO_EMAIL: process.env.AWANKU_DEMO_EMAIL,
  AWANKU_DEMO_PASSWORD: process.env.AWANKU_DEMO_PASSWORD,
};
process.env.STORAGE_ROOT = root;
delete process.env.AWANKU_DEMO_EMAIL;
delete process.env.AWANKU_DEMO_PASSWORD;

const dbPath = path.join(root, 'db.json');
const demoId = 'usr-nadia-demo';
const makeEmail = () => `${crypto.randomUUID()}@example.invalid`;
const makePassword = () => crypto.randomBytes(24).toString('base64url');
const configEmail = makeEmail();
const configPassword = makePassword();

test('demo authentication is opt-in and rotates credentials without losing files', async (t) => {
  t.after(() => {
    for (const [key, value] of Object.entries(savedEnv)) {
      if (value === undefined) delete process.env[key];
      else process.env[key] = value;
    }
    fs.rmSync(root, { recursive: true, force: true });
  });

  const { LocalCloudStore, cloudStore } = await import('./storageStore');
  const normalEmail = makeEmail();
  const normalPassword = makePassword();
  const legacyEmail = makeEmail();
  const legacyPassword = makePassword();
  const legacyToken = crypto.randomBytes(32).toString('hex');

  const normal = cloudStore.register('Pengguna Uji', normalEmail, normalPassword);
  const vaultDir = path.join(root, 'vault', demoId);
  const preservedFile = path.join(vaultDir, 'preserve.txt');
  const savedContent = 'File demo yang sudah ada.';
  fs.mkdirSync(vaultDir, { recursive: true });
  fs.writeFileSync(preservedFile, savedContent, 'utf8');

  await t.test('fresh storage does not seed a demo account', () => {
    const state = JSON.parse(fs.readFileSync(dbPath, 'utf8'));
    assert.equal(state.users.length, 1);
    assert.equal(state.users[0].id, normal.user.id);
    assert.equal(cloudStore.login(normalEmail, normalPassword).user.id, normal.user.id);
  });

  await t.test('legacy demo account and token are locked by default', () => {
    const state = JSON.parse(fs.readFileSync(dbPath, 'utf8'));
    const salt = crypto.randomBytes(16).toString('hex');
    const now = new Date().toISOString();
    state.users.push({
      id: demoId, name: 'Demo Uji', email: legacyEmail, avatarUrl: null,
      createdAt: now, passwordSalt: salt,
      passwordHash: crypto.scryptSync(legacyPassword, salt, 64).toString('hex'),
    });
    state.sessions.push({ token: legacyToken, userId: demoId, createdAt: now });
    fs.writeFileSync(dbPath, JSON.stringify(state), 'utf8');
    const store = new LocalCloudStore();
    assert.throws(() => store.login(legacyEmail, legacyPassword), /Email atau kata sandi tidak sesuai/);
    assert.equal(store.getUserByToken(legacyToken), null);
    assert.equal(store.getUserByToken(normal.token)?.id, normal.user.id);
    assert.equal(fs.readFileSync(preservedFile, 'utf8'), savedContent);
    const after = JSON.parse(fs.readFileSync(dbPath, 'utf8'));
    assert.equal(after.sessions.some((session: { userId: string }) => session.userId === demoId), false);
  });

  let demoToken = '';
  await t.test('server configuration enables manual demo login and preserves the vault', () => {
    process.env.AWANKU_DEMO_EMAIL = configEmail;
    process.env.AWANKU_DEMO_PASSWORD = configPassword;
    const store = new LocalCloudStore();
    assert.throws(() => store.login(legacyEmail, legacyPassword), /Email atau kata sandi tidak sesuai/);
    const result = store.login(configEmail, configPassword);
    demoToken = result.token;
    assert.equal(result.user.id, demoId);
    assert.equal(result.user.email, configEmail);
    assert.equal(store.getUserByToken(demoToken)?.id, demoId);
    assert.equal(store.getUserByToken(normal.token)?.id, normal.user.id);
    assert.equal(fs.readFileSync(preservedFile, 'utf8'), savedContent);
    assert.throws(() => store.changePassword(demoId, configPassword, makePassword()), /konfigurasi server/);
    const raw = fs.readFileSync(dbPath, 'utf8');
    assert.equal(raw.includes(configPassword), false);
    assert.equal(JSON.parse(raw).users.filter((user: { id: string }) => user.id === demoId).length, 1);
  });

  await t.test('rotating configuration revokes only demo sessions', () => {
    const nextPassword = makePassword();
    process.env.AWANKU_DEMO_PASSWORD = nextPassword;
    const store = new LocalCloudStore();
    assert.equal(store.getUserByToken(demoToken), null);
    assert.equal(store.getUserByToken(normal.token)?.id, normal.user.id);
    assert.throws(() => store.login(configEmail, configPassword), /Email atau kata sandi tidak sesuai/);
    const replacement = store.login(configEmail, nextPassword);
    assert.equal(replacement.user.id, demoId);
    assert.equal(fs.readFileSync(preservedFile, 'utf8'), savedContent);
    delete process.env.AWANKU_DEMO_EMAIL;
    delete process.env.AWANKU_DEMO_PASSWORD;
    const disabled = new LocalCloudStore();
    assert.equal(disabled.getUserByToken(replacement.token), null);
    assert.throws(() => disabled.login(configEmail, nextPassword), /Email atau kata sandi tidak sesuai/);
    assert.equal(disabled.getUserByToken(normal.token)?.id, normal.user.id);
  });

  await t.test('partial configuration and conflicting accounts fail closed', () => {
    process.env.AWANKU_DEMO_EMAIL = configEmail;
    assert.throws(() => new LocalCloudStore(), /Konfigurasi demo tidak valid/);
    process.env.AWANKU_DEMO_EMAIL = normalEmail;
    process.env.AWANKU_DEMO_PASSWORD = makePassword();
    assert.throws(() => new LocalCloudStore(), /bertabrakan/);
  });

  await t.test('configured fresh storage seeds sample folders without plaintext passwords', () => {
    delete process.env.AWANKU_DEMO_EMAIL;
    delete process.env.AWANKU_DEMO_PASSWORD;
    // Reset only this disposable test fixture; never use a real user vault.
    fs.rmSync(root, { recursive: true, force: true });
    const freshEmail = makeEmail();
    const freshPassword = makePassword();
    process.env.AWANKU_DEMO_EMAIL = freshEmail;
    process.env.AWANKU_DEMO_PASSWORD = freshPassword;
    const store = new LocalCloudStore();
    const result = store.login(freshEmail, freshPassword);
    assert.equal(result.user.id, demoId);
    assert.ok(store.getWorkspaceData(demoId).folders.length > 0);
    assert.equal(fs.readFileSync(dbPath, 'utf8').includes(freshPassword), false);
  });
});
