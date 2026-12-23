# Z Browser

Browser ringan tampilan kayak Arc buat Mac. Tab di sidebar gradasi,
ruang kerja per topik, favorit yang dipin, dan tab yang tidak dibuka
tidur beneran — cuma tab aktif yang hidup, jadi ringan dan hemat
baterai. Mesinnya bawaan Mac (WebKit, kayak Safari), bukan mesin
sendiri kayak Chrome/Arc, jadi aplikasinya kecil.

## Pasang

1. Unduh `Z-Browser-0.1.0-macOS-x64.dmg` dari halaman Releases.
2. Buka DMG-nya, seret **Z Browser** ke Applications, pilih Replace/Ganti — update menimpa versi lama; data dan login tetap.
3. Klik kanan → Open pertama kali (belum ditandatangani Apple).
   Habis itu buka seperti biasa. Tanpa npm.

Terpisah dari Z Deck dan Gamerz, tidak menimpa apa pun.

## Cara pakai

- **Tab di sidebar** — klik buat pindah, × buat tutup, `+ Tab baru`
  atau Cmd+T buat tab baru, Cmd+W tutup, Cmd+L ke kolom alamat,
  Cmd+R muat ulang.
- **Tab tidur** — tab yang tidak dibuka tidak jalan sama sekali.
  Pas dibuka lagi, halamannya dimuat ulang dari awal (riwayat
  back/forward tab itu ikut hilang). Itu tukarannya biar ringan.
- **Ruang kerja** — Kerja / Z Project / Pribadi di bawah sidebar,
  tiap ruang punya tabnya sendiri.
- **Favorit** — grid di atas sidebar; pin halaman aktif pakai bintang di
  kolom alamat, lepas pin pakai × pas kursor di atasnya.
- **Kolom alamat** — ketik alamat atau kata pencarian, Enter.
- **Unduhan** — masuk folder Unduhan Mac, file lama tidak ditimpa.
- **Riwayat** — tersimpan lokal di Mac ini saja, kelihatan di tab
  baru, bisa dihapus dari situ.

## Yang belum ada

- Ekstensi Chrome tidak bisa.
- Sinkron tab/riwayat antar perangkat tidak ada.
- Password tersimpan Google tidak ikut; login manual di aplikasi,
  sesinya tersimpan di Mac ini.
- Split view belum ada.
- Reader mode / ad blocker bawaan belum ada; iklan tampil kayak
  browser biasa.

Aplikasi tidak resmi, tidak berafiliasi dengan Arc, Apple, atau Meta.

DMG dibangun otomatis di GitHub Actions tiap push ke main.
Release DMG terbit sebagai prerelease build-<nomor>.
Tab tidur: cuma tab aktif yang hidup.
Ruang kerja: Kerja, Z Project, Pribadi.
Favorit dipin dari kolom alamat.
Unduhan masuk folder Unduhan Mac.
