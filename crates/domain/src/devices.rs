//! Bluetooth devices: what they are, and what earphones say about their charge.

/// What a device is, as far as its picture goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Headphones,
    Speaker,
    Mouse,
    Keyboard,
    Gamepad,
    Phone,
    Computer,
    Other,
}

impl Kind {
    /// From the "class of device" every classic Bluetooth device gives.
    #[must_use]
    pub fn from_class(class: u32) -> Self {
        let minor = (class >> 2) & 0x3f;
        match (class >> 8) & 0x1f {
            1 => Self::Computer,
            2 => Self::Phone,
            // Speakers, car audio and hi-fi.
            4 if matches!(minor, 5 | 8 | 10) => Self::Speaker,
            4 => Self::Headphones,
            // Two bits say keyboard and pointer, the rest what else it is.
            5 if minor & 0x10 != 0 => Self::Keyboard,
            5 if minor & 0x20 != 0 => Self::Mouse,
            5 if matches!(minor, 1 | 2) => Self::Gamepad,
            _ => Self::Other,
        }
    }

    /// From the "appearance" a Bluetooth Low Energy device may give.
    #[must_use]
    pub fn from_appearance(appearance: u16) -> Self {
        match (appearance >> 6, appearance & 0x3f) {
            (0x01, _) => Self::Phone,
            (0x02, _) => Self::Computer,
            (0x0f, 1) => Self::Keyboard,
            (0x0f, 2) => Self::Mouse,
            (0x0f, 3 | 4) => Self::Gamepad,
            (0x21, _) => Self::Speaker,
            (0x25, _) => Self::Headphones,
            _ => Self::Other,
        }
    }

    /// Devices of this kind fall asleep and come back many times a day.
    #[must_use]
    pub fn sleeps_often(self) -> bool {
        matches!(self, Self::Mouse | Self::Keyboard)
    }
}

/// Apple's number among Bluetooth companies.
pub const APPLE: u16 = 0x004C;

/// The shape of the case AirPods come in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Case {
    Tall,
    Wide,
}

/// The case of the AirPods with this product number; `None` for other devices, AirPods Max
/// included, which have none that opens.
#[must_use]
pub fn airpods_case(vendor: u16, product: u16) -> Option<Case> {
    match (vendor, product) {
        (APPLE, 0x2002 | 0x200F) => Some(Case::Tall),
        (APPLE, 0x200E | 0x2013 | 0x2014 | 0x2019 | 0x201B | 0x2024 | 0x2027) => Some(Case::Wide),
        _ => None,
    }
}

/// The charge of a pair of earphones and their case in percent, where known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Charges {
    pub left: Option<u8>,
    pub right: Option<u8>,
    pub case: Option<u8>,
}

impl Charges {
    #[must_use]
    pub fn is_known(self) -> bool {
        self.left.or(self.right).or(self.case).is_some()
    }
}

/// What AirPods send to everyone around: their product number and charge, to the nearest ten
/// percent. `data` is an advertisement's data for [`APPLE`], a row of messages, each with its type
/// and length.
#[must_use]
pub fn airpods_charges(mut data: &[u8]) -> Option<(u16, Charges)> {
    const PAIRING: u8 = 0x07;
    /// The first byte of the message of a pair that is in use, not being paired.
    const IN_USE: u8 = 0x01;
    while let [kind, length, rest @ ..] = data {
        let message = rest.get(..usize::from(*length))?;
        if *kind == PAIRING
            && let [IN_USE, low, high, status, buds, case, ..] = message
        {
            // The one that sends comes first in the message, whichever it is.
            let left_sends = status & 0x20 != 0;
            let (first, second) = (percent(buds & 0x0f), percent(buds >> 4));
            let (left, right) = if left_sends {
                (first, second)
            } else {
                (second, first)
            };
            let charges = Charges {
                left,
                right,
                case: percent(case & 0x0f),
            };
            return Some((u16::from_le_bytes([*low, *high]), charges));
        }
        data = &rest[usize::from(*length)..];
    }
    None
}

/// Tenths of a full charge; 15 stands for unknown.
fn percent(tenths: u8) -> Option<u8> {
    (tenths <= 10).then_some(tenths * 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_and_appearances_name_the_kind() {
        assert_eq!(Kind::from_class(2_360_324), Kind::Headphones);
        assert_eq!(Kind::from_class(2_360_344), Kind::Headphones);
        assert_eq!(Kind::from_class(0x24_0414), Kind::Speaker);
        assert_eq!(Kind::from_class(0x5a_020c), Kind::Phone);
        assert_eq!(Kind::from_class(0x00_2540), Kind::Keyboard);
        assert_eq!(Kind::from_class(0x00_2580), Kind::Mouse);
        assert_eq!(Kind::from_class(0x00_2508), Kind::Gamepad);
        assert_eq!(Kind::from_class(0), Kind::Other);
        assert_eq!(Kind::from_appearance(961), Kind::Keyboard);
        assert_eq!(Kind::from_appearance(962), Kind::Mouse);
        assert_eq!(Kind::from_appearance(0x0941), Kind::Headphones);
        assert_eq!(Kind::from_appearance(0), Kind::Other);
    }

    #[test]
    fn the_charge_of_airpods_is_read_for_each_side() {
        let mut data = vec![
            0x10, 0x01, 0x00, 0x07, 0x19, 0x01, 0x0F, 0x20, 0x20, 0x98, 0xB5,
        ];
        data.resize(5 + 0x19, 0);
        let known = |left, right, case| Charges {
            left: Some(left),
            right: Some(right),
            case: Some(case),
        };
        assert_eq!(airpods_charges(&data), Some((0x200F, known(80, 90, 50))));
        data[8] = 0;
        assert_eq!(airpods_charges(&data), Some((0x200F, known(90, 80, 50))));
        data[9] = 0xF8;
        data[10] = 0x0F;
        let (_, charges) = airpods_charges(&data).unwrap();
        assert_eq!((charges.left, charges.right), (None, Some(80)));
        assert_eq!(charges.case, None);
        assert!(charges.is_known());
    }

    #[test]
    fn other_and_broken_data_says_nothing() {
        for data in [
            &[][..],
            &[0x07],
            &[0x07, 0x19, 0x01],
            &[0x07, 0x02, 0x01, 0x0F],
            &[0x10, 0x05, 0x01, 0x18],
            &[0x10, 0x00],
        ] {
            assert_eq!(airpods_charges(data), None);
        }
    }
}
