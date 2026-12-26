//! What brings a card: Bluetooth devices that connect (ADR 0025) and notifications (ADR 0031).

use platform::bluetooth::{BluetoothNotice, ConnectionWatch};
use platform::monitor::Monitor;
use platform::window::WindowRef;

use super::Dock;

impl Dock {
    /// Listens while the setting is on. The main dock does it for all.
    pub(super) fn watch_bluetooth(&mut self, window: WindowRef) {
        if !self.settings.bluetooth_card || self.is_side() {
            self.bluetooth = None;
        } else if self.bluetooth.is_none() {
            self.bluetooth = ConnectionWatch::new(window)
                .inspect(|watch| {
                    self.log.info(format_args!(
                        "listening to {} Bluetooth adapters",
                        watch.adapters()
                    ));
                })
                .inspect_err(|error| self.log.warn(format_args!("{error}")))
                .ok();
        }
    }

    pub(super) fn toggle_bluetooth_card(&mut self, window: WindowRef) {
        self.settings.bluetooth_card = !self.settings.bluetooth_card;
        self.save_settings();
        self.watch_bluetooth(window);
        self.show_panel();
    }

    pub(super) fn toggle_notice_cards(&mut self) {
        self.settings.notice_cards = !self.settings.notice_cards;
        self.save_settings();
        self.show_panel();
    }

    /// Whether new notifications show as cards of the dock's (ADR 0031).
    pub(crate) fn wants_notice_cards(&self) -> bool {
        self.settings.notice_cards
    }

    pub(super) fn note_bluetooth(&mut self, notice: BluetoothNotice) {
        let Some(watch) = &mut self.bluetooth else {
            return;
        };
        match notice {
            BluetoothNotice::AdapterCame => watch.open(),
            BluetoothNotice::AdapterLeaves => watch.close(),
            BluetoothNotice::Connected(_) | BluetoothNotice::Disconnected(_) => {
                self.connections.push(notice);
            }
        }
    }

    pub(crate) fn take_connections(&mut self) -> Vec<BluetoothNotice> {
        std::mem::take(&mut self.connections)
    }

    /// Where a card may show: not over a program that fills the screen.
    pub(crate) fn card_monitor(&self) -> Option<Monitor> {
        if self.covered || !self.settings.bluetooth_card {
            return None;
        }
        self.place().map(|(monitor, _)| monitor)
    }
}
