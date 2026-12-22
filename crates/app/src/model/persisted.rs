//! Kalıcı bir belgenin çalışan uygulamadaki kopyası: güncel değer, gecikmeli
//! kayıt ve kalıcı olmayan kip. `SettingsService` ve `LibraryService` bunu
//! kullanır; sinyalleri ve tür özelindeki API'yi onlar sağlar.

use std::cell::RefCell;
use std::time::Duration;

use gtk::glib;
use store::{StoreError, TomlStore, Versioned};

/// Son değişiklikten sonra diske yazmadan önce beklenen süre: kaydırıcı
/// sürüklenirken ya da art arda tıklamada her adımda yazılmaz.
const SAVE_DELAY: Duration = Duration::from_millis(400);

/// Yeni kayıt numaraları için cihaza (ve oturuma) özgü rastgele tohum
/// (ADR 0027). Şifreleme için değil; yalnızca çakışmasın diye. Asla 0 değil.
fn id_seed() -> u64 {
    let high = u64::from(glib::random_int());
    let low = u64::from(glib::random_int());
    ((high << 32) | low).max(1)
}

#[derive(Debug)]
pub struct Persisted<T> {
    current: RefCell<T>,
    /// `None`: belge diske yazılmaz (açılışta okunamadıysa ya da konum yoksa).
    store: Option<TomlStore<T>>,
    pending_save: RefCell<Option<glib::SourceId>>,
}

impl<T: Versioned + PartialEq> Persisted<T> {
    pub fn new(initial: T, store: Option<TomlStore<T>>) -> Self {
        let mut doc = initial.sanitized();
        doc.set_id_seed(id_seed());
        Self {
            current: RefCell::new(doc),
            store,
            pending_save: RefCell::new(None),
        }
    }

    /// Standart konumdan yükler. Okunamazsa varsayılanla ve kalıcı olmayan
    /// kipte başlar; kullanıcının dosyası düzeltilene kadar asla ezilmez.
    /// Dönen metin, kullanıcıya gösterilecek uyarıdır.
    pub fn load_default(what: &str) -> (Self, Option<String>) {
        match TomlStore::<T>::open_default() {
            Err(e) => {
                tracing::warn!("{what}: konum belirlenemedi: {e}");
                (
                    Self::new(T::default(), None),
                    Some(format!("{what} kaydedilemeyecek: {e}")),
                )
            }
            Ok(store) => match store.load() {
                Ok(doc) => (Self::new(doc, Some(store)), None),
                Err(e) => {
                    tracing::warn!("{what}: yüklenemedi: {e}");
                    let msg = format!(
                        "{what} okunamadı; varsayılanlar kullanılıyor ve değişiklikler kaydedilmeyecek: {e}"
                    );
                    (Self::new(T::default(), None), Some(msg))
                }
            },
        }
    }

    pub fn get(&self) -> T {
        self.current.borrow().clone()
    }

    pub fn is_persistent(&self) -> bool {
        self.store.is_some()
    }

    /// Değeri değiştirir ve `normalized()` eder (düzenleme doğrulanmış
    /// tiplerle yapılır; dosyadan okunan belge tam `sanitized()`dan geçer).
    /// Gerçekten değiştiyse `true`.
    pub fn update(&self, f: impl FnOnce(&mut T)) -> bool {
        let mut next = self.get();
        f(&mut next);
        let next = next.normalized();
        if next == *self.current.borrow() {
            return false;
        }
        self.current.replace(next);
        true
    }

    /// Kaydı `SAVE_DELAY` sonrasına planlar; önceki plan iptal edilir.
    /// `on_due`, zamanı gelince çağrılır ve `take_due()` + `save_now()` yapmalıdır.
    pub fn schedule_save(&self, on_due: impl FnOnce() + 'static) {
        if !self.is_persistent() {
            return;
        }
        if let Some(source) = self.pending_save.take() {
            source.remove();
        }
        let source = glib::timeout_add_local_once(SAVE_DELAY, on_due);
        self.pending_save.replace(Some(source));
    }

    /// Zamanı gelen kaydın kimliğini bırakır (kaynak zaten çalışıyor).
    pub fn take_due(&self) {
        self.pending_save.take();
    }

    /// Bekleyen bir kayıt varsa iptal eder ve `true` döner (flush için).
    pub fn cancel_pending(&self) -> bool {
        match self.pending_save.take() {
            Some(source) => {
                source.remove();
                true
            }
            None => false,
        }
    }

    pub fn save_now(&self) -> Result<(), StoreError> {
        match &self.store {
            Some(store) => store.save(&self.get()),
            None => Ok(()),
        }
    }
}
