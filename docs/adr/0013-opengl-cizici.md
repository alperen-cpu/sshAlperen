# ADR 0013: OpenGL çizici (gl)

- Durum: Kabul edildi
- Tarih: 2026-12-09
- İlgili: ADR 0002 (GTK4, libadwaita, VTE).

## Bağlam
GTK 4.22 Wayland'de varsayılan olarak Vulkan çiziciyi (`GskVulkanRenderer`)
kullanır. Geliştirme makinesinde (Intel UHD + NVIDIA hibrit, GNOME Wayland,
VTE 0.84) terminalde gözle görülür takılma ve donmalar oldu. GTK Intel
iGPU'yu seçiyordu; uygulama kodunda ana iş parçacığını bloklayan bir iş
bulunmadı. Aynı sürüm `GSK_RENDERER=ngl` ile açıldığında takılma görülmedi
(GTK 4.22'de `ngl`nin adı `gl` oldu; eski ad uyarı verir).

## Karar
- Uygulama, GTK başlamadan önce `GSK_RENDERER` tanımlı değilse ona
  `gl` verir (`main.rs: choose_renderer`).
- Kullanıcının verdiği `GSK_RENDERER` değeri her zaman geçerlidir
  (ör. `GSK_RENDERER=vulkan sshalperen` ile eski davranışa dönülür).
- Değişken uygulamanın başlattığı süreçlere (ssh, yerel kabuk) de geçer;
  oradan açılan GTK uygulamaları da `gl` kullanır. Bu zararsız kabul edildi.

## Sonuçlar
- Terminal çizimi akıcı; `gl` GTK'nın olgun, desteklenen çizicisidir.
- GTK ileride Vulkan tarafını düzeltirse karar yeniden değerlendirilir:
  `GSK_RENDERER=vulkan` ile denenip bu ADR güncellenir.
