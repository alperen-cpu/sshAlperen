# ADR 0002: Arayüz GTK4 + libadwaita, terminal VTE

- Durum: Kabul edildi
- Tarih: 2026-12-04

## Bağlam
Projenin çıkış noktası, Electron tabanlı istemcilerin Ubuntu'daki yavaşlığı.
Tauri Linux'ta WebKitGTK kullanır; xterm.js orada da yavaştır.

## Karar
Yerel GTK4 + libadwaita arayüzü (gtk-rs bağlamaları) ve GNOME Terminal'in
motoru VTE (`vte4`).

## Sonuçlar
- Düşük bellek kullanımı, GPU ile çizim, Ubuntu ile uyumlu görünüm.
- Terminal emülasyonu yıllardır kullanılan, bakımı yapılan bir kütüphanede.
- Hedef platform Linux. Diğer platformlar bu kararın kapsamı dışında.
- En düşük sistem: GTK 4.18, libadwaita 1.8, VTE 0.80 (Ubuntu 26.04).
