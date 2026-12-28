//! Public D-Bus serialization checks for the rexafs compatibility patch.
use zbus::{
    message::{EndianSig, Flags, Header, PrimaryHeader, Type},
    zvariant::{Endian, Value, serialized::Context, to_bytes},
};

#[test]
fn extension_fields_preserve_the_following_member() {
    for endian in [Endian::Little, Endian::Big] {
        let context = Context::new_dbus(endian, 0);
        let mut primary = PrimaryHeader::new(Type::MethodCall, 0);
        primary.set_endian_sig(endian.into());
        let fields = vec![
            (
                1u8,
                Value::from(zbus::zvariant::ObjectPath::try_from("/org/example").unwrap()),
            ),
            (10, Value::from("extension")),
            (11, Value::from(vec![1u32, 2, 3])),
            (3, Value::from("Ping")),
        ];
        let encoded = to_bytes(context, &(primary, fields)).unwrap();
        let (header, consumed) = encoded.deserialize::<Header<'_>>().unwrap();
        assert_eq!(consumed, encoded.len());
        assert_eq!(header.path().unwrap().as_str(), "/org/example");
        assert_eq!(header.member().unwrap().as_str(), "Ping");
    }
}

#[test]
fn extension_flags_survive_a_round_trip_alongside_known_flags() {
    let context = Context::new_dbus(Endian::Little, 0);
    let bits = Flags::NoAutoStart as u8 | 0x08;
    let wire = (EndianSig::Little, Type::MethodCall, bits, 1u8, 0u32, 1u32);
    let encoded = to_bytes(context, &wire).unwrap();
    let (primary, _) = encoded.deserialize::<PrimaryHeader>().unwrap();
    assert_eq!(primary.flags(), Flags::NoAutoStart);
    let round_trip = to_bytes(context, &primary).unwrap();
    assert_eq!(round_trip.bytes(), encoded.bytes());
}
