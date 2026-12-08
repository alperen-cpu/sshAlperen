//! `SessionSpec`'i GObject sinyalleriyle taşımak için sarmalayıcı.
//! (`domain` GLib'e bağımlı olmasın diye sarmalama burada yapılır.)

use domain::SessionSpec;
use gtk::glib;

#[derive(Debug, Clone, glib::Boxed)]
#[boxed_type(name = "SshAlperenSessionRequest")]
pub struct SessionRequest {
    pub spec: SessionSpec,
    /// Yeni sekme yerine son oturum sekmesinde yan bölmede açılsın.
    pub split: bool,
}
