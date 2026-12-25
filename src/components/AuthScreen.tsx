import React, { useState } from 'react';
import { Cloud, Eye, EyeOff, FolderTree, HardDrive, Lock, ArrowRight } from 'lucide-react';
import { cloudApi } from '../services/api';
import type { UserProfile } from '../types/cloud';

interface AuthScreenProps {
  onAuthenticated: (user: UserProfile) => void;
}

const EDITORIAL_VAULT_IMAGE = '/src/assets/images/login_editorial_vault_1795363492357.jpg';

export function AuthScreen({ onAuthenticated }: AuthScreenProps) {
  const [mode, setMode] = useState<'login' | 'register'>('login');
  const [name, setName] = useState('');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [showPassword, setShowPassword] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [imageFailed, setImageFailed] = useState(false);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);

    if (mode === 'register' && name.trim().length < 2) {
      setError('Masukkan nama lengkap minimal 2 karakter.');
      return;
    }
    if (!email.trim() || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim())) {
      setError('Masukkan alamat email yang valid.');
      return;
    }
    if (password.length < 6) {
      setError('Kata sandi harus terdiri dari minimal 6 karakter.');
      return;
    }

    setSubmitting(true);
    try {
      const result =
        mode === 'login'
          ? await cloudApi.login(email.trim(), password)
          : await cloudApi.register(name.trim(), email.trim(), password);
      onAuthenticated(result.user);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Gagal memproses autentikasi.');
    } finally {
      setSubmitting(false);
    }
  };

  const handleDemoLogin = async () => {
    setError(null);
    setSubmitting(true);
    try {
      const result = await cloudApi.login('nadia@awanku.id', 'awanku2026');
      onAuthenticated(result.user);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Gagal masuk ke akun demo.');
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="min-h-screen lg:h-screen lg:overflow-hidden grid grid-cols-1 lg:grid-cols-12 items-stretch">
      {/* Left Auth Column */}
      <div className="lg:col-span-6 xl:col-span-5 flex flex-col justify-between auth-aurora px-6 py-6 sm:px-12 lg:px-14 border-r border-white/60 overflow-y-auto">
        {/* Top Wordmark */}
        <header className="flex items-center justify-between">
          <div className="flex items-center gap-2.5 text-slate-900">
            <span className="flex h-10 w-10 items-center justify-center rounded-2xl brand-gradient shadow-lg shadow-violet-300/60 text-indigo-950">
              <Cloud className="h-5 w-5" aria-hidden="true" />
            </span>
            <span className="font-display text-xl font-bold tracking-tight whitespace-nowrap gradient-text">
              AwanKu
            </span>
          </div>
          <span className="text-xs font-semibold text-violet-800 bg-white/70 border border-white rounded-full px-2.5 py-1 shadow-sm shadow-violet-300/40 whitespace-nowrap">
            Storage Internal PC
          </span>
        </header>

        {/* Auth Form Core */}
        <main className="my-auto py-8 max-w-md w-full mx-auto">
          <div className="mb-7">
            <h1 className="font-display text-3xl sm:text-[2rem] font-bold tracking-tight text-slate-900 text-balance leading-tight">
              {mode === 'login'
                ? 'Masuk ke ruang penyimpanan pribadi Anda'
                : 'Buat akun cloud pribadi baru'}
            </h1>
            <p className="mt-2.5 text-sm text-slate-600 leading-relaxed">
              {mode === 'login'
                ? 'Kelola dokumen, foto, dan struktur folder bertingkat yang tersimpan langsung di disk internal PC.'
                : 'Setiap akun mendapatkan direktori pribadi terisolasi dengan akses login terlindungi.'}
            </p>
          </div>

          {/* Mode Segmented Control */}
          <div
            className="grid grid-cols-2 gap-1 p-1 brand-gradient-soft border border-white/70 shadow-sm shadow-violet-300/40 rounded-xl mb-5"
            role="tablist"
            aria-label="Pilih mode autentikasi"
          >
            <button
              type="button"
              role="tab"
              aria-selected={mode === 'login'}
              onClick={() => {
                setMode('login');
                setError(null);
              }}
              className={`py-2 px-4 text-sm font-medium rounded-md transition-colors whitespace-nowrap ${
                mode === 'login'
                  ? 'brand-gradient text-indigo-950 shadow-md shadow-violet-300/50'
                  : 'text-slate-700 hover:text-violet-800 hover:bg-white/70'
              }`}
            >
              Masuk
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={mode === 'register'}
              onClick={() => {
                setMode('register');
                setError(null);
              }}
              className={`py-2 px-4 text-sm font-medium rounded-md transition-colors whitespace-nowrap ${
                mode === 'register'
                  ? 'brand-gradient text-indigo-950 shadow-md shadow-violet-300/50'
                  : 'text-slate-700 hover:text-violet-800 hover:bg-white/70'
              }`}
            >
              Daftar Akun
            </button>
          </div>

          {error && (
            <div
              role="alert"
              className="mb-4 rounded-lg border border-red-200 bg-red-50 px-4 py-3 text-sm text-red-700"
            >
              {error}
            </div>
          )}

          <form onSubmit={handleSubmit} noValidate className="space-y-4">
            {mode === 'register' && (
              <div>
                <label htmlFor="auth-name" className="block text-sm font-medium text-slate-700 mb-1.5">
                  Nama Lengkap
                </label>
                <input
                  id="auth-name"
                  type="text"
                  autoComplete="name"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  placeholder="Contoh: Nadia Kusuma"
                  className="w-full h-11 rounded-xl border border-violet-200 bg-white/90 shadow-sm shadow-violet-600/5 px-3.5 text-sm text-slate-900 placeholder:text-slate-400 focus:border-violet-500 focus:outline-none focus:ring-2 focus:ring-violet-500/20 transition-colors"
                />
              </div>
            )}

            <div>
              <label htmlFor="auth-email" className="block text-sm font-medium text-slate-700 mb-1.5">
                Alamat Email
              </label>
              <input
                id="auth-email"
                type="email"
                autoComplete="email"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                placeholder="nama@domain.id"
                className="w-full h-11 rounded-xl border border-violet-200 bg-white/90 shadow-sm shadow-violet-600/5 px-3.5 text-sm text-slate-900 placeholder:text-slate-400 focus:border-violet-500 focus:outline-none focus:ring-2 focus:ring-violet-500/20 transition-colors"
              />
            </div>

            <div>
              <label htmlFor="auth-password" className="block text-sm font-medium text-slate-700 mb-1.5">
                Kata Sandi
              </label>
              <div className="relative">
                <input
                  id="auth-password"
                  type={showPassword ? 'text' : 'password'}
                  autoComplete={mode === 'login' ? 'current-password' : 'new-password'}
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  placeholder="Minimal 6 karakter"
                  className="w-full h-11 rounded-xl border border-violet-200 bg-white/90 shadow-sm shadow-violet-600/5 pl-3.5 pr-11 text-sm text-slate-900 placeholder:text-slate-400 focus:border-violet-500 focus:outline-none focus:ring-2 focus:ring-violet-500/20 transition-colors"
                />
                <button
                  type="button"
                  onClick={() => setShowPassword((prev) => !prev)}
                  aria-label={showPassword ? 'Sembunyikan kata sandi' : 'Tampilkan kata sandi'}
                  className="absolute right-2 top-1/2 -translate-y-1/2 h-8 w-8 flex items-center justify-center rounded-md text-slate-500 hover:text-slate-900 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-violet-500"
                >
                  {showPassword ? <EyeOff className="h-4 w-4" /> : <Eye className="h-4 w-4" />}
                </button>
              </div>
            </div>

            <button
              type="submit"
              disabled={submitting}
              className="w-full h-11 mt-1 inline-flex items-center justify-center gap-2 rounded-xl brand-gradient shadow-md shadow-violet-300/50 px-5 text-sm font-bold text-indigo-950 hover:brightness-105 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-violet-500 focus-visible:ring-offset-2 disabled:opacity-60 transition-colors whitespace-nowrap"
            >
              <span>
                {submitting
                  ? 'Memproses...'
                  : mode === 'login'
                    ? 'Masuk ke Penyimpanan'
                    : 'Buat Akun & Masuk'}
              </span>
              {!submitting && <ArrowRight className="h-4 w-4" aria-hidden="true" />}
            </button>
          </form>

          {/* Demo Access Divider */}
          <div className="mt-6 pt-5 border-t border-slate-200">
            <div className="flex items-center justify-between gap-4 mb-2.5">
              <span className="text-xs font-medium text-slate-500">
                Ingin langsung mencoba ruang kerja terisi?
              </span>
            </div>
            <button
              type="button"
              disabled={submitting}
              onClick={handleDemoLogin}
              className="w-full h-10 inline-flex items-center justify-center gap-2 rounded-xl border border-amber-300/80 bg-gradient-to-r from-amber-50 via-orange-50 to-pink-50 px-4 text-sm font-semibold text-amber-900 shadow-sm shadow-amber-500/10 hover:from-amber-100 hover:via-orange-100 hover:to-pink-100 hover:border-amber-400 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-amber-500 disabled:opacity-60 transition-colors whitespace-nowrap"
            >
              Masuk dengan Akun Demo (nadia@awanku.id)
            </button>
          </div>
        </main>

        {/* Quiet Footer */}
        <footer className="text-xs text-slate-500 flex items-center justify-between gap-4 pt-4 border-t border-slate-100">
          <span>AwanKu Personal Cloud</span>
          <span>Data tersimpan lokal di perangkat Anda</span>
        </footer>
      </div>

      {/* Right Editorial Showcase Column */}
      <aside className="hidden lg:block lg:col-span-6 xl:col-span-7 relative h-full overflow-hidden bg-violet-200">
        {!imageFailed ? (
          <img
            src={EDITORIAL_VAULT_IMAGE}
            alt="Ruang arsitektur kaca dan batu kapur modern yang tenang mencerminkan penyimpanan cloud pribadi"
            referrerPolicy="no-referrer"
            onError={() => setImageFailed(true)}
            className="absolute inset-0 h-full w-full object-cover"
          />
        ) : (
          <div className="absolute inset-0 h-full w-full bg-gradient-to-br from-sky-300 via-violet-300 to-pink-300" />
        )}

        {/* Measured Contrast Scrim */}
        <div
          className="absolute inset-0 bg-gradient-to-t from-indigo-950/85 via-violet-900/35 to-pink-300/20"
          aria-hidden="true"
        />

        <div className="absolute inset-x-0 bottom-0 p-10 xl:p-14 text-white">
          <p className="text-sm font-semibold text-amber-200 tracking-wide mb-2.5">
            Kendali Penuh Atas Data Anda
          </p>
          <h2 className="font-display text-3xl xl:text-[2.1rem] font-semibold tracking-tight leading-snug max-w-xl text-balance">
            Penyimpanan cloud pribadi langsung di storage internal PC, tanpa ketergantungan pihak ketiga.
          </h2>

          <div className="mt-7 pt-7 border-t border-white/20 grid grid-cols-3 gap-6 max-w-2xl">
            <div>
              <HardDrive className="h-5 w-5 text-sky-300 mb-2" aria-hidden="true" />
              <h3 className="text-sm font-semibold text-white">Disk Internal PC</h3>
              <p className="mt-1 text-xs text-slate-200 leading-relaxed">
                Folder dan berkas tersinkron langsung di sistem direktori lokal.
              </p>
            </div>
            <div>
              <FolderTree className="h-5 w-5 text-amber-300 mb-2" aria-hidden="true" />
              <h3 className="text-sm font-semibold text-white">Struktur Bertingkat</h3>
              <p className="mt-1 text-xs text-slate-200 leading-relaxed">
                Buat, ganti nama, hapus folder, dan pindahkan file dengan cepat.
              </p>
            </div>
            <div>
              <Lock className="h-5 w-5 text-fuchsia-300 mb-2" aria-hidden="true" />
              <h3 className="text-sm font-semibold text-white">Akses Terproteksi</h3>
              <p className="mt-1 text-xs text-slate-200 leading-relaxed">
                Login terenkripsi dengan isolasi ruang berkas per akun pengguna.
              </p>
            </div>
          </div>
        </div>
      </aside>
    </div>
  );
}
