pub mod noctum_ {
    #[derive(Debug, Default, PartialEq, Clone)]
    pub struct Header {
        /// 1 Hesper, 2 Selkie, 3 Talos
        pub r#instrument: u32,
        /// of the instrument's parameter list
        pub r#revision: u32,
        pub r#name: ::heapless::String<32>,
        pub r#author: ::heapless::String<32>,
        pub r#comment: ::heapless::String<256>,
        pub r#tags: ::heapless::Vec<::heapless::String<24>, 8>,
    }
    impl Header {
        /// Return a reference to `instrument`
        #[inline]
        pub fn r#instrument(&self) -> &u32 {
            &self.r#instrument
        }
        /// Return a mutable reference to `instrument`
        #[inline]
        pub fn mut_instrument(&mut self) -> &mut u32 {
            &mut self.r#instrument
        }
        /// Set the value of `instrument`
        #[inline]
        pub fn set_instrument(&mut self, value: u32) -> &mut Self {
            self.r#instrument = value.into();
            self
        }
        /// Builder method that sets the value of `instrument`. Useful for initializing the message.
        #[inline]
        pub fn init_instrument(mut self, value: u32) -> Self {
            self.r#instrument = value.into();
            self
        }
        /// Return a reference to `revision`
        #[inline]
        pub fn r#revision(&self) -> &u32 {
            &self.r#revision
        }
        /// Return a mutable reference to `revision`
        #[inline]
        pub fn mut_revision(&mut self) -> &mut u32 {
            &mut self.r#revision
        }
        /// Set the value of `revision`
        #[inline]
        pub fn set_revision(&mut self, value: u32) -> &mut Self {
            self.r#revision = value.into();
            self
        }
        /// Builder method that sets the value of `revision`. Useful for initializing the message.
        #[inline]
        pub fn init_revision(mut self, value: u32) -> Self {
            self.r#revision = value.into();
            self
        }
        /// Return a reference to `name`
        #[inline]
        pub fn r#name(&self) -> &::heapless::String<32> {
            &self.r#name
        }
        /// Return a mutable reference to `name`
        #[inline]
        pub fn mut_name(&mut self) -> &mut ::heapless::String<32> {
            &mut self.r#name
        }
        /// Set the value of `name`
        #[inline]
        pub fn set_name(&mut self, value: ::heapless::String<32>) -> &mut Self {
            self.r#name = value.into();
            self
        }
        /// Builder method that sets the value of `name`. Useful for initializing the message.
        #[inline]
        pub fn init_name(mut self, value: ::heapless::String<32>) -> Self {
            self.r#name = value.into();
            self
        }
        /// Return a reference to `author`
        #[inline]
        pub fn r#author(&self) -> &::heapless::String<32> {
            &self.r#author
        }
        /// Return a mutable reference to `author`
        #[inline]
        pub fn mut_author(&mut self) -> &mut ::heapless::String<32> {
            &mut self.r#author
        }
        /// Set the value of `author`
        #[inline]
        pub fn set_author(&mut self, value: ::heapless::String<32>) -> &mut Self {
            self.r#author = value.into();
            self
        }
        /// Builder method that sets the value of `author`. Useful for initializing the message.
        #[inline]
        pub fn init_author(mut self, value: ::heapless::String<32>) -> Self {
            self.r#author = value.into();
            self
        }
        /// Return a reference to `comment`
        #[inline]
        pub fn r#comment(&self) -> &::heapless::String<256> {
            &self.r#comment
        }
        /// Return a mutable reference to `comment`
        #[inline]
        pub fn mut_comment(&mut self) -> &mut ::heapless::String<256> {
            &mut self.r#comment
        }
        /// Set the value of `comment`
        #[inline]
        pub fn set_comment(&mut self, value: ::heapless::String<256>) -> &mut Self {
            self.r#comment = value.into();
            self
        }
        /// Builder method that sets the value of `comment`. Useful for initializing the message.
        #[inline]
        pub fn init_comment(mut self, value: ::heapless::String<256>) -> Self {
            self.r#comment = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Header {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#instrument;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    2u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#revision;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    3u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#name;
                        {
                            decoder.decode_string(mut_ref)?;
                        };
                    }
                    4u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#author;
                        {
                            decoder.decode_string(mut_ref)?;
                        };
                    }
                    5u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#comment;
                        {
                            decoder.decode_string(mut_ref)?;
                        };
                    }
                    6u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut val: ::heapless::String<24> = ::core::default::Default::default();
                        let mut_ref = &mut val;
                        {
                            decoder.decode_string(mut_ref)?;
                        };
                        if let (Err(_), false) = (
                            self.r#tags.pb_push(val),
                            decoder.ignore_repeated_cap_err,
                        ) {
                            return Err(::micropb::DecodeError::Capacity);
                        }
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Header {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(33usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(33usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(258usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(25usize), | size | (size + 1usize) * 8usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#instrument;
                if *val_ref != 0 {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#revision;
                if *val_ref != 0 {
                    encoder.encode_varint32(16u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#name;
                if !val_ref.is_empty() {
                    encoder.encode_varint32(26u32)?;
                    encoder.encode_string(val_ref)?;
                }
            }
            {
                let val_ref = &self.r#author;
                if !val_ref.is_empty() {
                    encoder.encode_varint32(34u32)?;
                    encoder.encode_string(val_ref)?;
                }
            }
            {
                let val_ref = &self.r#comment;
                if !val_ref.is_empty() {
                    encoder.encode_varint32(42u32)?;
                    encoder.encode_string(val_ref)?;
                }
            }
            {
                for (i, val_ref) in self.r#tags.iter().enumerate() {
                    encoder.encode_varint32(50u32)?;
                    encoder.encode_string(val_ref)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#instrument;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#revision;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#name;
                if !val_ref.is_empty() {
                    size += 1usize + ::micropb::size::sizeof_len_record(val_ref.len());
                }
            }
            {
                let val_ref = &self.r#author;
                if !val_ref.is_empty() {
                    size += 1usize + ::micropb::size::sizeof_len_record(val_ref.len());
                }
            }
            {
                let val_ref = &self.r#comment;
                if !val_ref.is_empty() {
                    size += 1usize + ::micropb::size::sizeof_len_record(val_ref.len());
                }
            }
            {
                for (i, val_ref) in self.r#tags.iter().enumerate() {
                    size += 1usize + ::micropb::size::sizeof_len_record(val_ref.len());
                }
            }
            size
        }
    }
    #[derive(Debug, Default, PartialEq, Clone)]
    pub struct Common {
        pub r#name: ::heapless::String<32>,
        pub r#enabled: bool,
        /// inclusive; low above high is no key
        pub r#key_low: u32,
        pub r#key_high: u32,
        pub r#transpose: i32,
        /// 0 the device's, 1-16, 17 MPE lower, 18 MPE upper
        pub r#channel: u32,
        /// 0 = an equal share
        pub r#voices: u32,
        pub r#volume: f32,
        pub r#pan: f32,
    }
    impl Common {
        /// Return a reference to `name`
        #[inline]
        pub fn r#name(&self) -> &::heapless::String<32> {
            &self.r#name
        }
        /// Return a mutable reference to `name`
        #[inline]
        pub fn mut_name(&mut self) -> &mut ::heapless::String<32> {
            &mut self.r#name
        }
        /// Set the value of `name`
        #[inline]
        pub fn set_name(&mut self, value: ::heapless::String<32>) -> &mut Self {
            self.r#name = value.into();
            self
        }
        /// Builder method that sets the value of `name`. Useful for initializing the message.
        #[inline]
        pub fn init_name(mut self, value: ::heapless::String<32>) -> Self {
            self.r#name = value.into();
            self
        }
        /// Return a reference to `enabled`
        #[inline]
        pub fn r#enabled(&self) -> &bool {
            &self.r#enabled
        }
        /// Return a mutable reference to `enabled`
        #[inline]
        pub fn mut_enabled(&mut self) -> &mut bool {
            &mut self.r#enabled
        }
        /// Set the value of `enabled`
        #[inline]
        pub fn set_enabled(&mut self, value: bool) -> &mut Self {
            self.r#enabled = value.into();
            self
        }
        /// Builder method that sets the value of `enabled`. Useful for initializing the message.
        #[inline]
        pub fn init_enabled(mut self, value: bool) -> Self {
            self.r#enabled = value.into();
            self
        }
        /// Return a reference to `key_low`
        #[inline]
        pub fn r#key_low(&self) -> &u32 {
            &self.r#key_low
        }
        /// Return a mutable reference to `key_low`
        #[inline]
        pub fn mut_key_low(&mut self) -> &mut u32 {
            &mut self.r#key_low
        }
        /// Set the value of `key_low`
        #[inline]
        pub fn set_key_low(&mut self, value: u32) -> &mut Self {
            self.r#key_low = value.into();
            self
        }
        /// Builder method that sets the value of `key_low`. Useful for initializing the message.
        #[inline]
        pub fn init_key_low(mut self, value: u32) -> Self {
            self.r#key_low = value.into();
            self
        }
        /// Return a reference to `key_high`
        #[inline]
        pub fn r#key_high(&self) -> &u32 {
            &self.r#key_high
        }
        /// Return a mutable reference to `key_high`
        #[inline]
        pub fn mut_key_high(&mut self) -> &mut u32 {
            &mut self.r#key_high
        }
        /// Set the value of `key_high`
        #[inline]
        pub fn set_key_high(&mut self, value: u32) -> &mut Self {
            self.r#key_high = value.into();
            self
        }
        /// Builder method that sets the value of `key_high`. Useful for initializing the message.
        #[inline]
        pub fn init_key_high(mut self, value: u32) -> Self {
            self.r#key_high = value.into();
            self
        }
        /// Return a reference to `transpose`
        #[inline]
        pub fn r#transpose(&self) -> &i32 {
            &self.r#transpose
        }
        /// Return a mutable reference to `transpose`
        #[inline]
        pub fn mut_transpose(&mut self) -> &mut i32 {
            &mut self.r#transpose
        }
        /// Set the value of `transpose`
        #[inline]
        pub fn set_transpose(&mut self, value: i32) -> &mut Self {
            self.r#transpose = value.into();
            self
        }
        /// Builder method that sets the value of `transpose`. Useful for initializing the message.
        #[inline]
        pub fn init_transpose(mut self, value: i32) -> Self {
            self.r#transpose = value.into();
            self
        }
        /// Return a reference to `channel`
        #[inline]
        pub fn r#channel(&self) -> &u32 {
            &self.r#channel
        }
        /// Return a mutable reference to `channel`
        #[inline]
        pub fn mut_channel(&mut self) -> &mut u32 {
            &mut self.r#channel
        }
        /// Set the value of `channel`
        #[inline]
        pub fn set_channel(&mut self, value: u32) -> &mut Self {
            self.r#channel = value.into();
            self
        }
        /// Builder method that sets the value of `channel`. Useful for initializing the message.
        #[inline]
        pub fn init_channel(mut self, value: u32) -> Self {
            self.r#channel = value.into();
            self
        }
        /// Return a reference to `voices`
        #[inline]
        pub fn r#voices(&self) -> &u32 {
            &self.r#voices
        }
        /// Return a mutable reference to `voices`
        #[inline]
        pub fn mut_voices(&mut self) -> &mut u32 {
            &mut self.r#voices
        }
        /// Set the value of `voices`
        #[inline]
        pub fn set_voices(&mut self, value: u32) -> &mut Self {
            self.r#voices = value.into();
            self
        }
        /// Builder method that sets the value of `voices`. Useful for initializing the message.
        #[inline]
        pub fn init_voices(mut self, value: u32) -> Self {
            self.r#voices = value.into();
            self
        }
        /// Return a reference to `volume`
        #[inline]
        pub fn r#volume(&self) -> &f32 {
            &self.r#volume
        }
        /// Return a mutable reference to `volume`
        #[inline]
        pub fn mut_volume(&mut self) -> &mut f32 {
            &mut self.r#volume
        }
        /// Set the value of `volume`
        #[inline]
        pub fn set_volume(&mut self, value: f32) -> &mut Self {
            self.r#volume = value.into();
            self
        }
        /// Builder method that sets the value of `volume`. Useful for initializing the message.
        #[inline]
        pub fn init_volume(mut self, value: f32) -> Self {
            self.r#volume = value.into();
            self
        }
        /// Return a reference to `pan`
        #[inline]
        pub fn r#pan(&self) -> &f32 {
            &self.r#pan
        }
        /// Return a mutable reference to `pan`
        #[inline]
        pub fn mut_pan(&mut self) -> &mut f32 {
            &mut self.r#pan
        }
        /// Set the value of `pan`
        #[inline]
        pub fn set_pan(&mut self, value: f32) -> &mut Self {
            self.r#pan = value.into();
            self
        }
        /// Builder method that sets the value of `pan`. Useful for initializing the message.
        #[inline]
        pub fn init_pan(mut self, value: f32) -> Self {
            self.r#pan = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Common {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#name;
                        {
                            decoder.decode_string(mut_ref)?;
                        };
                    }
                    2u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#enabled;
                        {
                            let val = decoder.decode_bool()?;
                            *mut_ref = val as _;
                        };
                    }
                    3u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#key_low;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    4u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#key_high;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    5u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#transpose;
                        {
                            let val = decoder.decode_sint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    6u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#channel;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    7u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#voices;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    8u32 => {
                        if tag.wire_type() != 5u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#volume;
                        {
                            let val = decoder.decode_float()?;
                            *mut_ref = val as _;
                        };
                    }
                    9u32 => {
                        if tag.wire_type() != 5u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#pan;
                        {
                            let val = decoder.decode_float()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Common {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(33usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(1usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(4usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(4usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#name;
                if !val_ref.is_empty() {
                    encoder.encode_varint32(10u32)?;
                    encoder.encode_string(val_ref)?;
                }
            }
            {
                let val_ref = &self.r#enabled;
                if *val_ref {
                    encoder.encode_varint32(16u32)?;
                    encoder.encode_bool(*val_ref)?;
                }
            }
            {
                let val_ref = &self.r#key_low;
                if *val_ref != 0 {
                    encoder.encode_varint32(24u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#key_high;
                if *val_ref != 0 {
                    encoder.encode_varint32(32u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#transpose;
                if *val_ref != 0 {
                    encoder.encode_varint32(40u32)?;
                    encoder.encode_sint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#channel;
                if *val_ref != 0 {
                    encoder.encode_varint32(48u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#voices;
                if *val_ref != 0 {
                    encoder.encode_varint32(56u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#volume;
                if *val_ref != 0.0 {
                    encoder.encode_varint32(69u32)?;
                    encoder.encode_float(*val_ref)?;
                }
            }
            {
                let val_ref = &self.r#pan;
                if *val_ref != 0.0 {
                    encoder.encode_varint32(77u32)?;
                    encoder.encode_float(*val_ref)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#name;
                if !val_ref.is_empty() {
                    size += 1usize + ::micropb::size::sizeof_len_record(val_ref.len());
                }
            }
            {
                let val_ref = &self.r#enabled;
                if *val_ref {
                    size += 1usize + 1;
                }
            }
            {
                let val_ref = &self.r#key_low;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#key_high;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#transpose;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_sint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#channel;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#voices;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#volume;
                if *val_ref != 0.0 {
                    size += 1usize + 4;
                }
            }
            {
                let val_ref = &self.r#pan;
                if *val_ref != 0.0 {
                    size += 1usize + 4;
                }
            }
            size
        }
    }
    /// Left out when all is as in the MPE specification.
    #[derive(Debug, Default, PartialEq, Clone, Copy)]
    pub struct Mpe {
        pub r#member_bend: f32,
        pub r#manager_bend: f32,
        pub r#relative_timbre: bool,
    }
    impl Mpe {
        /// Return a reference to `member_bend`
        #[inline]
        pub fn r#member_bend(&self) -> &f32 {
            &self.r#member_bend
        }
        /// Return a mutable reference to `member_bend`
        #[inline]
        pub fn mut_member_bend(&mut self) -> &mut f32 {
            &mut self.r#member_bend
        }
        /// Set the value of `member_bend`
        #[inline]
        pub fn set_member_bend(&mut self, value: f32) -> &mut Self {
            self.r#member_bend = value.into();
            self
        }
        /// Builder method that sets the value of `member_bend`. Useful for initializing the message.
        #[inline]
        pub fn init_member_bend(mut self, value: f32) -> Self {
            self.r#member_bend = value.into();
            self
        }
        /// Return a reference to `manager_bend`
        #[inline]
        pub fn r#manager_bend(&self) -> &f32 {
            &self.r#manager_bend
        }
        /// Return a mutable reference to `manager_bend`
        #[inline]
        pub fn mut_manager_bend(&mut self) -> &mut f32 {
            &mut self.r#manager_bend
        }
        /// Set the value of `manager_bend`
        #[inline]
        pub fn set_manager_bend(&mut self, value: f32) -> &mut Self {
            self.r#manager_bend = value.into();
            self
        }
        /// Builder method that sets the value of `manager_bend`. Useful for initializing the message.
        #[inline]
        pub fn init_manager_bend(mut self, value: f32) -> Self {
            self.r#manager_bend = value.into();
            self
        }
        /// Return a reference to `relative_timbre`
        #[inline]
        pub fn r#relative_timbre(&self) -> &bool {
            &self.r#relative_timbre
        }
        /// Return a mutable reference to `relative_timbre`
        #[inline]
        pub fn mut_relative_timbre(&mut self) -> &mut bool {
            &mut self.r#relative_timbre
        }
        /// Set the value of `relative_timbre`
        #[inline]
        pub fn set_relative_timbre(&mut self, value: bool) -> &mut Self {
            self.r#relative_timbre = value.into();
            self
        }
        /// Builder method that sets the value of `relative_timbre`. Useful for initializing the message.
        #[inline]
        pub fn init_relative_timbre(mut self, value: bool) -> Self {
            self.r#relative_timbre = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Mpe {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 5u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#member_bend;
                        {
                            let val = decoder.decode_float()?;
                            *mut_ref = val as _;
                        };
                    }
                    2u32 => {
                        if tag.wire_type() != 5u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#manager_bend;
                        {
                            let val = decoder.decode_float()?;
                            *mut_ref = val as _;
                        };
                    }
                    3u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#relative_timbre;
                        {
                            let val = decoder.decode_bool()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Mpe {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(4usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(4usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(1usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#member_bend;
                if *val_ref != 0.0 {
                    encoder.encode_varint32(13u32)?;
                    encoder.encode_float(*val_ref)?;
                }
            }
            {
                let val_ref = &self.r#manager_bend;
                if *val_ref != 0.0 {
                    encoder.encode_varint32(21u32)?;
                    encoder.encode_float(*val_ref)?;
                }
            }
            {
                let val_ref = &self.r#relative_timbre;
                if *val_ref {
                    encoder.encode_varint32(24u32)?;
                    encoder.encode_bool(*val_ref)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#member_bend;
                if *val_ref != 0.0 {
                    size += 1usize + 4;
                }
            }
            {
                let val_ref = &self.r#manager_bend;
                if *val_ref != 0.0 {
                    size += 1usize + 4;
                }
            }
            {
                let val_ref = &self.r#relative_timbre;
                if *val_ref {
                    size += 1usize + 1;
                }
            }
            size
        }
    }
    #[derive(Debug, Default, PartialEq, Clone)]
    pub struct AssetRef {
        pub r#role: u32,
        pub r#kind: u32,
        pub r#id: ::heapless::Vec<u8, 32>,
        pub r#name: ::heapless::String<32>,
    }
    impl AssetRef {
        /// Return a reference to `role`
        #[inline]
        pub fn r#role(&self) -> &u32 {
            &self.r#role
        }
        /// Return a mutable reference to `role`
        #[inline]
        pub fn mut_role(&mut self) -> &mut u32 {
            &mut self.r#role
        }
        /// Set the value of `role`
        #[inline]
        pub fn set_role(&mut self, value: u32) -> &mut Self {
            self.r#role = value.into();
            self
        }
        /// Builder method that sets the value of `role`. Useful for initializing the message.
        #[inline]
        pub fn init_role(mut self, value: u32) -> Self {
            self.r#role = value.into();
            self
        }
        /// Return a reference to `kind`
        #[inline]
        pub fn r#kind(&self) -> &u32 {
            &self.r#kind
        }
        /// Return a mutable reference to `kind`
        #[inline]
        pub fn mut_kind(&mut self) -> &mut u32 {
            &mut self.r#kind
        }
        /// Set the value of `kind`
        #[inline]
        pub fn set_kind(&mut self, value: u32) -> &mut Self {
            self.r#kind = value.into();
            self
        }
        /// Builder method that sets the value of `kind`. Useful for initializing the message.
        #[inline]
        pub fn init_kind(mut self, value: u32) -> Self {
            self.r#kind = value.into();
            self
        }
        /// Return a reference to `id`
        #[inline]
        pub fn r#id(&self) -> &::heapless::Vec<u8, 32> {
            &self.r#id
        }
        /// Return a mutable reference to `id`
        #[inline]
        pub fn mut_id(&mut self) -> &mut ::heapless::Vec<u8, 32> {
            &mut self.r#id
        }
        /// Set the value of `id`
        #[inline]
        pub fn set_id(&mut self, value: ::heapless::Vec<u8, 32>) -> &mut Self {
            self.r#id = value.into();
            self
        }
        /// Builder method that sets the value of `id`. Useful for initializing the message.
        #[inline]
        pub fn init_id(mut self, value: ::heapless::Vec<u8, 32>) -> Self {
            self.r#id = value.into();
            self
        }
        /// Return a reference to `name`
        #[inline]
        pub fn r#name(&self) -> &::heapless::String<32> {
            &self.r#name
        }
        /// Return a mutable reference to `name`
        #[inline]
        pub fn mut_name(&mut self) -> &mut ::heapless::String<32> {
            &mut self.r#name
        }
        /// Set the value of `name`
        #[inline]
        pub fn set_name(&mut self, value: ::heapless::String<32>) -> &mut Self {
            self.r#name = value.into();
            self
        }
        /// Builder method that sets the value of `name`. Useful for initializing the message.
        #[inline]
        pub fn init_name(mut self, value: ::heapless::String<32>) -> Self {
            self.r#name = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for AssetRef {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#role;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    2u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#kind;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    3u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#id;
                        {
                            decoder.decode_bytes(mut_ref)?;
                        };
                    }
                    4u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#name;
                        {
                            decoder.decode_string(mut_ref)?;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for AssetRef {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(33usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(33usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#role;
                if *val_ref != 0 {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#kind;
                if *val_ref != 0 {
                    encoder.encode_varint32(16u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#id;
                if !val_ref.is_empty() {
                    encoder.encode_varint32(26u32)?;
                    encoder.encode_bytes(val_ref)?;
                }
            }
            {
                let val_ref = &self.r#name;
                if !val_ref.is_empty() {
                    encoder.encode_varint32(34u32)?;
                    encoder.encode_string(val_ref)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#role;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#kind;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#id;
                if !val_ref.is_empty() {
                    size += 1usize + ::micropb::size::sizeof_len_record(val_ref.len());
                }
            }
            {
                let val_ref = &self.r#name;
                if !val_ref.is_empty() {
                    size += 1usize + ::micropb::size::sizeof_len_record(val_ref.len());
                }
            }
            size
        }
    }
    /// A route of the modulation matrix that is not as the init patch has it.
    #[derive(Debug, Default, PartialEq, Clone, Copy)]
    pub struct Mod {
        pub r#slot: u32,
        pub r#enabled: bool,
        pub r#source: u32,
        pub r#destination: u32,
        pub r#amount: f32,
    }
    impl Mod {
        /// Return a reference to `slot`
        #[inline]
        pub fn r#slot(&self) -> &u32 {
            &self.r#slot
        }
        /// Return a mutable reference to `slot`
        #[inline]
        pub fn mut_slot(&mut self) -> &mut u32 {
            &mut self.r#slot
        }
        /// Set the value of `slot`
        #[inline]
        pub fn set_slot(&mut self, value: u32) -> &mut Self {
            self.r#slot = value.into();
            self
        }
        /// Builder method that sets the value of `slot`. Useful for initializing the message.
        #[inline]
        pub fn init_slot(mut self, value: u32) -> Self {
            self.r#slot = value.into();
            self
        }
        /// Return a reference to `enabled`
        #[inline]
        pub fn r#enabled(&self) -> &bool {
            &self.r#enabled
        }
        /// Return a mutable reference to `enabled`
        #[inline]
        pub fn mut_enabled(&mut self) -> &mut bool {
            &mut self.r#enabled
        }
        /// Set the value of `enabled`
        #[inline]
        pub fn set_enabled(&mut self, value: bool) -> &mut Self {
            self.r#enabled = value.into();
            self
        }
        /// Builder method that sets the value of `enabled`. Useful for initializing the message.
        #[inline]
        pub fn init_enabled(mut self, value: bool) -> Self {
            self.r#enabled = value.into();
            self
        }
        /// Return a reference to `source`
        #[inline]
        pub fn r#source(&self) -> &u32 {
            &self.r#source
        }
        /// Return a mutable reference to `source`
        #[inline]
        pub fn mut_source(&mut self) -> &mut u32 {
            &mut self.r#source
        }
        /// Set the value of `source`
        #[inline]
        pub fn set_source(&mut self, value: u32) -> &mut Self {
            self.r#source = value.into();
            self
        }
        /// Builder method that sets the value of `source`. Useful for initializing the message.
        #[inline]
        pub fn init_source(mut self, value: u32) -> Self {
            self.r#source = value.into();
            self
        }
        /// Return a reference to `destination`
        #[inline]
        pub fn r#destination(&self) -> &u32 {
            &self.r#destination
        }
        /// Return a mutable reference to `destination`
        #[inline]
        pub fn mut_destination(&mut self) -> &mut u32 {
            &mut self.r#destination
        }
        /// Set the value of `destination`
        #[inline]
        pub fn set_destination(&mut self, value: u32) -> &mut Self {
            self.r#destination = value.into();
            self
        }
        /// Builder method that sets the value of `destination`. Useful for initializing the message.
        #[inline]
        pub fn init_destination(mut self, value: u32) -> Self {
            self.r#destination = value.into();
            self
        }
        /// Return a reference to `amount`
        #[inline]
        pub fn r#amount(&self) -> &f32 {
            &self.r#amount
        }
        /// Return a mutable reference to `amount`
        #[inline]
        pub fn mut_amount(&mut self) -> &mut f32 {
            &mut self.r#amount
        }
        /// Set the value of `amount`
        #[inline]
        pub fn set_amount(&mut self, value: f32) -> &mut Self {
            self.r#amount = value.into();
            self
        }
        /// Builder method that sets the value of `amount`. Useful for initializing the message.
        #[inline]
        pub fn init_amount(mut self, value: f32) -> Self {
            self.r#amount = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Mod {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#slot;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    2u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#enabled;
                        {
                            let val = decoder.decode_bool()?;
                            *mut_ref = val as _;
                        };
                    }
                    3u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#source;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    4u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#destination;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    5u32 => {
                        if tag.wire_type() != 5u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#amount;
                        {
                            let val = decoder.decode_float()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Mod {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(1usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(4usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#slot;
                if *val_ref != 0 {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#enabled;
                if *val_ref {
                    encoder.encode_varint32(16u32)?;
                    encoder.encode_bool(*val_ref)?;
                }
            }
            {
                let val_ref = &self.r#source;
                if *val_ref != 0 {
                    encoder.encode_varint32(24u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#destination;
                if *val_ref != 0 {
                    encoder.encode_varint32(32u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#amount;
                if *val_ref != 0.0 {
                    encoder.encode_varint32(45u32)?;
                    encoder.encode_float(*val_ref)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#slot;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#enabled;
                if *val_ref {
                    size += 1usize + 1;
                }
            }
            {
                let val_ref = &self.r#source;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#destination;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#amount;
                if *val_ref != 0.0 {
                    size += 1usize + 4;
                }
            }
            size
        }
    }
    #[derive(Debug, Default, Clone)]
    pub struct Hesper {
        /// position = parameter
        pub r#values: ::heapless::Vec<f32, 128>,
        pub r#mods: ::heapless::Vec<Mod, 24>,
        /// semitones from the lowest note
        pub r#chord: ::heapless::Vec<u32, 16>,
        /// where the key ranges do not say it
        ///
        /// *Note:* The presence of this field is tracked separately in the `_has` field. It's recommended to access this field via the accessor rather than directly.
        pub r#split_point: u32,
        /// Tracks presence of optional and message fields
        pub _has: Hesper_::_Hazzer,
    }
    impl ::core::cmp::PartialEq for Hesper {
        fn eq(&self, other: &Self) -> bool {
            let mut ret = true;
            ret &= (self.r#values == other.r#values);
            ret &= (self.r#mods == other.r#mods);
            ret &= (self.r#chord == other.r#chord);
            ret &= (self.r#split_point() == other.r#split_point());
            ret
        }
    }
    impl Hesper {
        /// Return a reference to `split_point` as an `Option`
        #[inline]
        pub fn r#split_point(&self) -> ::core::option::Option<&u32> {
            self._has.r#split_point().then_some(&self.r#split_point)
        }
        /// Set the value and presence of `split_point`
        #[inline]
        pub fn set_split_point(&mut self, value: u32) -> &mut Self {
            self._has.set_split_point();
            self.r#split_point = value.into();
            self
        }
        /// Return a mutable reference to `split_point` as an `Option`
        #[inline]
        pub fn mut_split_point(&mut self) -> ::core::option::Option<&mut u32> {
            self._has.r#split_point().then_some(&mut self.r#split_point)
        }
        /// Clear the presence of `split_point`
        #[inline]
        pub fn clear_split_point(&mut self) -> &mut Self {
            self._has.clear_split_point();
            self
        }
        /// Take the value of `split_point` and clear its presence
        #[inline]
        pub fn take_split_point(&mut self) -> ::core::option::Option<u32> {
            let val = self
                ._has
                .r#split_point()
                .then(|| ::core::mem::take(&mut self.r#split_point));
            self._has.clear_split_point();
            val
        }
        /// Builder method that sets the value of `split_point`. Useful for initializing the message.
        #[inline]
        pub fn init_split_point(mut self, value: u32) -> Self {
            self.set_split_point(value);
            self
        }
    }
    impl ::micropb::MessageDecode for Hesper {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 5u8
                            && tag.wire_type() != ::micropb::WIRE_TYPE_LEN
                        {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        if tag.wire_type() == ::micropb::WIRE_TYPE_LEN {
                            decoder
                                .decode_packed(
                                    &mut self.r#values,
                                    |decoder| decoder.decode_float().map(|v| v as _),
                                )?;
                        } else {
                            if let (Err(_), false) = (
                                self.r#values.pb_push(decoder.decode_float()? as _),
                                decoder.ignore_repeated_cap_err,
                            ) {
                                return Err(::micropb::DecodeError::Capacity);
                            }
                        }
                    }
                    2u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut val: Mod = ::core::default::Default::default();
                        let mut_ref = &mut val;
                        {
                            decoder.decode_submessage_delimited(mut_ref)?;
                        };
                        if let (Err(_), false) = (
                            self.r#mods.pb_push(val),
                            decoder.ignore_repeated_cap_err,
                        ) {
                            return Err(::micropb::DecodeError::Capacity);
                        }
                    }
                    3u32 => {
                        if tag.wire_type() != 0u8
                            && tag.wire_type() != ::micropb::WIRE_TYPE_LEN
                        {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        if tag.wire_type() == ::micropb::WIRE_TYPE_LEN {
                            decoder
                                .decode_packed(
                                    &mut self.r#chord,
                                    |decoder| decoder.decode_varint32().map(|v| v as _),
                                )?;
                        } else {
                            if let (Err(_), false) = (
                                self.r#chord.pb_push(decoder.decode_varint32()? as _),
                                decoder.ignore_repeated_cap_err,
                            ) {
                                return Err(::micropb::DecodeError::Capacity);
                            }
                        }
                    }
                    4u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#split_point;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                        self._has.set_split_point();
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Hesper {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(4usize), | size |
                ::micropb::size::sizeof_len_record(128usize * size) + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::micropb::const_map!(< Mod as ::micropb::MessageEncode > ::MAX_SIZE, |
                size | ::micropb::size::sizeof_len_record(size)), | size | (size +
                1usize) * 24usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size |
                ::micropb::size::sizeof_len_record(16usize * size) + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                if !self.r#values.is_empty() {
                    let len = self.r#values.len() * 4usize;
                    encoder.encode_varint32(10u32)?;
                    encoder
                        .encode_packed(
                            len,
                            &self.r#values,
                            |encoder, val| {
                                let val_ref = &val;
                                encoder.encode_float(*val_ref)
                            },
                        )?;
                }
            }
            {
                for (i, val_ref) in self.r#mods.iter().enumerate() {
                    encoder.encode_varint32(18u32)?;
                    val_ref.encode_len_delimited(encoder)?;
                }
            }
            {
                if !self.r#chord.is_empty() {
                    let len = ::micropb::size::sizeof_packed(
                        &self.r#chord,
                        |val_ref| ::micropb::size::sizeof_varint32(*val_ref as _),
                    );
                    encoder.encode_varint32(26u32)?;
                    encoder
                        .encode_packed(
                            len,
                            &self.r#chord,
                            |encoder, val| {
                                let val_ref = &val;
                                encoder.encode_varint32(*val_ref as _)
                            },
                        )?;
                }
            }
            {
                if let ::core::option::Option::Some(val_ref) = self.r#split_point() {
                    encoder.encode_varint32(32u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                if !self.r#values.is_empty() {
                    let len = self.r#values.len() * 4usize;
                    size += 1usize + ::micropb::size::sizeof_len_record(len);
                }
            }
            {
                for (i, val_ref) in self.r#mods.iter().enumerate() {
                    size
                        += 1usize
                            + ::micropb::size::sizeof_len_record(val_ref.compute_size());
                }
            }
            {
                if !self.r#chord.is_empty() {
                    let len = ::micropb::size::sizeof_packed(
                        &self.r#chord,
                        |val_ref| ::micropb::size::sizeof_varint32(*val_ref as _),
                    );
                    size += 1usize + ::micropb::size::sizeof_len_record(len);
                }
            }
            {
                if let ::core::option::Option::Some(val_ref) = self.r#split_point() {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            size
        }
    }
    /// Inner types for `Hesper`
    pub mod Hesper_ {
        /// Compact bitfield for tracking presence of optional and message fields
        #[derive(Debug, Default, PartialEq, Clone, Copy)]
        pub struct _Hazzer([u8; 1]);
        impl _Hazzer {
            /// New hazzer with all fields set to off
            #[inline]
            pub const fn _new() -> Self {
                Self([0; 1])
            }
            /// Query presence of `split_point`
            #[inline]
            pub const fn r#split_point(&self) -> bool {
                (self.0[0] & 1) != 0
            }
            /// Set presence of `split_point`
            #[inline]
            pub const fn set_split_point(&mut self) -> &mut Self {
                let elem = &mut self.0[0];
                *elem |= 1;
                self
            }
            /// Clear presence of `split_point`
            #[inline]
            pub const fn clear_split_point(&mut self) -> &mut Self {
                let elem = &mut self.0[0];
                *elem &= !1;
                self
            }
            /// Builder method that sets the presence of `split_point`. Useful for initializing the Hazzer.
            #[inline]
            pub const fn init_split_point(mut self) -> Self {
                self.set_split_point();
                self
            }
        }
    }
    #[derive(Debug, Default, PartialEq, Clone)]
    pub struct Selkie {
        pub r#values: ::heapless::Vec<f32, 128>,
    }
    impl Selkie {}
    impl ::micropb::MessageDecode for Selkie {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 5u8
                            && tag.wire_type() != ::micropb::WIRE_TYPE_LEN
                        {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        if tag.wire_type() == ::micropb::WIRE_TYPE_LEN {
                            decoder
                                .decode_packed(
                                    &mut self.r#values,
                                    |decoder| decoder.decode_float().map(|v| v as _),
                                )?;
                        } else {
                            if let (Err(_), false) = (
                                self.r#values.pb_push(decoder.decode_float()? as _),
                                decoder.ignore_repeated_cap_err,
                            ) {
                                return Err(::micropb::DecodeError::Capacity);
                            }
                        }
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Selkie {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(4usize), | size |
                ::micropb::size::sizeof_len_record(128usize * size) + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                if !self.r#values.is_empty() {
                    let len = self.r#values.len() * 4usize;
                    encoder.encode_varint32(10u32)?;
                    encoder
                        .encode_packed(
                            len,
                            &self.r#values,
                            |encoder, val| {
                                let val_ref = &val;
                                encoder.encode_float(*val_ref)
                            },
                        )?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                if !self.r#values.is_empty() {
                    let len = self.r#values.len() * 4usize;
                    size += 1usize + ::micropb::size::sizeof_len_record(len);
                }
            }
            size
        }
    }
    /// What makes one drum sound, apart from how it is mixed.
    #[derive(Debug, Default, PartialEq, Clone)]
    pub struct TalosSound {
        /// position = parameter of a sound
        pub r#values: ::heapless::Vec<f32, 16>,
    }
    impl TalosSound {}
    impl ::micropb::MessageDecode for TalosSound {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 5u8
                            && tag.wire_type() != ::micropb::WIRE_TYPE_LEN
                        {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        if tag.wire_type() == ::micropb::WIRE_TYPE_LEN {
                            decoder
                                .decode_packed(
                                    &mut self.r#values,
                                    |decoder| decoder.decode_float().map(|v| v as _),
                                )?;
                        } else {
                            if let (Err(_), false) = (
                                self.r#values.pb_push(decoder.decode_float()? as _),
                                decoder.ignore_repeated_cap_err,
                            ) {
                                return Err(::micropb::DecodeError::Capacity);
                            }
                        }
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for TalosSound {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(4usize), | size |
                ::micropb::size::sizeof_len_record(16usize * size) + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                if !self.r#values.is_empty() {
                    let len = self.r#values.len() * 4usize;
                    encoder.encode_varint32(10u32)?;
                    encoder
                        .encode_packed(
                            len,
                            &self.r#values,
                            |encoder, val| {
                                let val_ref = &val;
                                encoder.encode_float(*val_ref)
                            },
                        )?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                if !self.r#values.is_empty() {
                    let len = self.r#values.len() * 4usize;
                    size += 1usize + ::micropb::size::sizeof_len_record(len);
                }
            }
            size
        }
    }
    #[derive(Debug, Default, Clone)]
    pub struct TalosVoice {
        /// *Note:* The presence of this field is tracked separately in the `_has` field. It's recommended to access this field via the accessor rather than directly.
        pub r#sound: TalosSound,
        /// position = parameter of its mix
        pub r#mix: ::heapless::Vec<f32, 12>,
        /// Tracks presence of optional and message fields
        pub _has: TalosVoice_::_Hazzer,
    }
    impl ::core::cmp::PartialEq for TalosVoice {
        fn eq(&self, other: &Self) -> bool {
            let mut ret = true;
            ret &= (self.r#sound() == other.r#sound());
            ret &= (self.r#mix == other.r#mix);
            ret
        }
    }
    impl TalosVoice {
        /// Return a reference to `sound` as an `Option`
        #[inline]
        pub fn r#sound(&self) -> ::core::option::Option<&TalosSound> {
            self._has.r#sound().then_some(&self.r#sound)
        }
        /// Set the value and presence of `sound`
        #[inline]
        pub fn set_sound(&mut self, value: TalosSound) -> &mut Self {
            self._has.set_sound();
            self.r#sound = value.into();
            self
        }
        /// Return a mutable reference to `sound` as an `Option`
        #[inline]
        pub fn mut_sound(&mut self) -> ::core::option::Option<&mut TalosSound> {
            self._has.r#sound().then_some(&mut self.r#sound)
        }
        /// Clear the presence of `sound`
        #[inline]
        pub fn clear_sound(&mut self) -> &mut Self {
            self._has.clear_sound();
            self
        }
        /// Take the value of `sound` and clear its presence
        #[inline]
        pub fn take_sound(&mut self) -> ::core::option::Option<TalosSound> {
            let val = self._has.r#sound().then(|| ::core::mem::take(&mut self.r#sound));
            self._has.clear_sound();
            val
        }
        /// Builder method that sets the value of `sound`. Useful for initializing the message.
        #[inline]
        pub fn init_sound(mut self, value: TalosSound) -> Self {
            self.set_sound(value);
            self
        }
    }
    impl ::micropb::MessageDecode for TalosVoice {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#sound;
                        {
                            decoder.decode_submessage_delimited(mut_ref)?;
                        };
                        self._has.set_sound();
                    }
                    2u32 => {
                        if tag.wire_type() != 5u8
                            && tag.wire_type() != ::micropb::WIRE_TYPE_LEN
                        {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        if tag.wire_type() == ::micropb::WIRE_TYPE_LEN {
                            decoder
                                .decode_packed(
                                    &mut self.r#mix,
                                    |decoder| decoder.decode_float().map(|v| v as _),
                                )?;
                        } else {
                            if let (Err(_), false) = (
                                self.r#mix.pb_push(decoder.decode_float()? as _),
                                decoder.ignore_repeated_cap_err,
                            ) {
                                return Err(::micropb::DecodeError::Capacity);
                            }
                        }
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for TalosVoice {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::micropb::const_map!(< TalosSound as ::micropb::MessageEncode >
                ::MAX_SIZE, | size | ::micropb::size::sizeof_len_record(size)), | size |
                size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(4usize), | size |
                ::micropb::size::sizeof_len_record(12usize * size) + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                if let ::core::option::Option::Some(val_ref) = self.r#sound() {
                    encoder.encode_varint32(10u32)?;
                    val_ref.encode_len_delimited(encoder)?;
                }
            }
            {
                if !self.r#mix.is_empty() {
                    let len = self.r#mix.len() * 4usize;
                    encoder.encode_varint32(18u32)?;
                    encoder
                        .encode_packed(
                            len,
                            &self.r#mix,
                            |encoder, val| {
                                let val_ref = &val;
                                encoder.encode_float(*val_ref)
                            },
                        )?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                if let ::core::option::Option::Some(val_ref) = self.r#sound() {
                    size
                        += 1usize
                            + ::micropb::size::sizeof_len_record(val_ref.compute_size());
                }
            }
            {
                if !self.r#mix.is_empty() {
                    let len = self.r#mix.len() * 4usize;
                    size += 1usize + ::micropb::size::sizeof_len_record(len);
                }
            }
            size
        }
    }
    /// Inner types for `TalosVoice`
    pub mod TalosVoice_ {
        /// Compact bitfield for tracking presence of optional and message fields
        #[derive(Debug, Default, PartialEq, Clone, Copy)]
        pub struct _Hazzer([u8; 1]);
        impl _Hazzer {
            /// New hazzer with all fields set to off
            #[inline]
            pub const fn _new() -> Self {
                Self([0; 1])
            }
            /// Query presence of `sound`
            #[inline]
            pub const fn r#sound(&self) -> bool {
                (self.0[0] & 1) != 0
            }
            /// Set presence of `sound`
            #[inline]
            pub const fn set_sound(&mut self) -> &mut Self {
                let elem = &mut self.0[0];
                *elem |= 1;
                self
            }
            /// Clear presence of `sound`
            #[inline]
            pub const fn clear_sound(&mut self) -> &mut Self {
                let elem = &mut self.0[0];
                *elem &= !1;
                self
            }
            /// Builder method that sets the presence of `sound`. Useful for initializing the Hazzer.
            #[inline]
            pub const fn init_sound(mut self) -> Self {
                self.set_sound();
                self
            }
        }
    }
    #[derive(Debug, Default, PartialEq, Clone)]
    pub struct Talos {
        pub r#voices: ::heapless::Vec<TalosVoice, 8>,
        /// position = parameter of the kit
        pub r#kit: ::heapless::Vec<f32, 32>,
    }
    impl Talos {}
    impl ::micropb::MessageDecode for Talos {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut val: TalosVoice = ::core::default::Default::default();
                        let mut_ref = &mut val;
                        {
                            decoder.decode_submessage_delimited(mut_ref)?;
                        };
                        if let (Err(_), false) = (
                            self.r#voices.pb_push(val),
                            decoder.ignore_repeated_cap_err,
                        ) {
                            return Err(::micropb::DecodeError::Capacity);
                        }
                    }
                    2u32 => {
                        if tag.wire_type() != 5u8
                            && tag.wire_type() != ::micropb::WIRE_TYPE_LEN
                        {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        if tag.wire_type() == ::micropb::WIRE_TYPE_LEN {
                            decoder
                                .decode_packed(
                                    &mut self.r#kit,
                                    |decoder| decoder.decode_float().map(|v| v as _),
                                )?;
                        } else {
                            if let (Err(_), false) = (
                                self.r#kit.pb_push(decoder.decode_float()? as _),
                                decoder.ignore_repeated_cap_err,
                            ) {
                                return Err(::micropb::DecodeError::Capacity);
                            }
                        }
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Talos {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::micropb::const_map!(< TalosVoice as ::micropb::MessageEncode >
                ::MAX_SIZE, | size | ::micropb::size::sizeof_len_record(size)), | size |
                (size + 1usize) * 8usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(4usize), | size |
                ::micropb::size::sizeof_len_record(32usize * size) + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                for (i, val_ref) in self.r#voices.iter().enumerate() {
                    encoder.encode_varint32(10u32)?;
                    val_ref.encode_len_delimited(encoder)?;
                }
            }
            {
                if !self.r#kit.is_empty() {
                    let len = self.r#kit.len() * 4usize;
                    encoder.encode_varint32(18u32)?;
                    encoder
                        .encode_packed(
                            len,
                            &self.r#kit,
                            |encoder, val| {
                                let val_ref = &val;
                                encoder.encode_float(*val_ref)
                            },
                        )?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                for (i, val_ref) in self.r#voices.iter().enumerate() {
                    size
                        += 1usize
                            + ::micropb::size::sizeof_len_record(val_ref.compute_size());
                }
            }
            {
                if !self.r#kit.is_empty() {
                    let len = self.r#kit.len() * 4usize;
                    size += 1usize + ::micropb::size::sizeof_len_record(len);
                }
            }
            size
        }
    }
    #[derive(Debug, Default, Clone)]
    pub struct Layer {
        /// *Note:* The presence of this field is tracked separately in the `_has` field. It's recommended to access this field via the accessor rather than directly.
        pub r#common: Common,
        /// *Note:* The presence of this field is tracked separately in the `_has` field. It's recommended to access this field via the accessor rather than directly.
        pub r#mpe: Mpe,
        pub r#assets: ::heapless::Vec<AssetRef, 4>,
        pub r#selected_pattern: u32,
        pub r#pattern_count: u32,
        pub r#sound: ::core::option::Option<Layer_::Sound>,
        /// Tracks presence of optional and message fields
        pub _has: Layer_::_Hazzer,
    }
    impl ::core::cmp::PartialEq for Layer {
        fn eq(&self, other: &Self) -> bool {
            let mut ret = true;
            ret &= (self.r#common() == other.r#common());
            ret &= (self.r#mpe() == other.r#mpe());
            ret &= (self.r#assets == other.r#assets);
            ret &= (self.r#selected_pattern == other.r#selected_pattern);
            ret &= (self.r#pattern_count == other.r#pattern_count);
            ret &= (self.r#sound == other.r#sound);
            ret
        }
    }
    impl Layer {
        /// Return a reference to `common` as an `Option`
        #[inline]
        pub fn r#common(&self) -> ::core::option::Option<&Common> {
            self._has.r#common().then_some(&self.r#common)
        }
        /// Set the value and presence of `common`
        #[inline]
        pub fn set_common(&mut self, value: Common) -> &mut Self {
            self._has.set_common();
            self.r#common = value.into();
            self
        }
        /// Return a mutable reference to `common` as an `Option`
        #[inline]
        pub fn mut_common(&mut self) -> ::core::option::Option<&mut Common> {
            self._has.r#common().then_some(&mut self.r#common)
        }
        /// Clear the presence of `common`
        #[inline]
        pub fn clear_common(&mut self) -> &mut Self {
            self._has.clear_common();
            self
        }
        /// Take the value of `common` and clear its presence
        #[inline]
        pub fn take_common(&mut self) -> ::core::option::Option<Common> {
            let val = self
                ._has
                .r#common()
                .then(|| ::core::mem::take(&mut self.r#common));
            self._has.clear_common();
            val
        }
        /// Builder method that sets the value of `common`. Useful for initializing the message.
        #[inline]
        pub fn init_common(mut self, value: Common) -> Self {
            self.set_common(value);
            self
        }
        /// Return a reference to `mpe` as an `Option`
        #[inline]
        pub fn r#mpe(&self) -> ::core::option::Option<&Mpe> {
            self._has.r#mpe().then_some(&self.r#mpe)
        }
        /// Set the value and presence of `mpe`
        #[inline]
        pub fn set_mpe(&mut self, value: Mpe) -> &mut Self {
            self._has.set_mpe();
            self.r#mpe = value.into();
            self
        }
        /// Return a mutable reference to `mpe` as an `Option`
        #[inline]
        pub fn mut_mpe(&mut self) -> ::core::option::Option<&mut Mpe> {
            self._has.r#mpe().then_some(&mut self.r#mpe)
        }
        /// Clear the presence of `mpe`
        #[inline]
        pub fn clear_mpe(&mut self) -> &mut Self {
            self._has.clear_mpe();
            self
        }
        /// Take the value of `mpe` and clear its presence
        #[inline]
        pub fn take_mpe(&mut self) -> ::core::option::Option<Mpe> {
            let val = self._has.r#mpe().then(|| ::core::mem::take(&mut self.r#mpe));
            self._has.clear_mpe();
            val
        }
        /// Builder method that sets the value of `mpe`. Useful for initializing the message.
        #[inline]
        pub fn init_mpe(mut self, value: Mpe) -> Self {
            self.set_mpe(value);
            self
        }
        /// Return a reference to `selected_pattern`
        #[inline]
        pub fn r#selected_pattern(&self) -> &u32 {
            &self.r#selected_pattern
        }
        /// Return a mutable reference to `selected_pattern`
        #[inline]
        pub fn mut_selected_pattern(&mut self) -> &mut u32 {
            &mut self.r#selected_pattern
        }
        /// Set the value of `selected_pattern`
        #[inline]
        pub fn set_selected_pattern(&mut self, value: u32) -> &mut Self {
            self.r#selected_pattern = value.into();
            self
        }
        /// Builder method that sets the value of `selected_pattern`. Useful for initializing the message.
        #[inline]
        pub fn init_selected_pattern(mut self, value: u32) -> Self {
            self.r#selected_pattern = value.into();
            self
        }
        /// Return a reference to `pattern_count`
        #[inline]
        pub fn r#pattern_count(&self) -> &u32 {
            &self.r#pattern_count
        }
        /// Return a mutable reference to `pattern_count`
        #[inline]
        pub fn mut_pattern_count(&mut self) -> &mut u32 {
            &mut self.r#pattern_count
        }
        /// Set the value of `pattern_count`
        #[inline]
        pub fn set_pattern_count(&mut self, value: u32) -> &mut Self {
            self.r#pattern_count = value.into();
            self
        }
        /// Builder method that sets the value of `pattern_count`. Useful for initializing the message.
        #[inline]
        pub fn init_pattern_count(mut self, value: u32) -> Self {
            self.r#pattern_count = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Layer {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#common;
                        {
                            decoder.decode_submessage_delimited(mut_ref)?;
                        };
                        self._has.set_common();
                    }
                    2u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#mpe;
                        {
                            decoder.decode_submessage_delimited(mut_ref)?;
                        };
                        self._has.set_mpe();
                    }
                    3u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut val: AssetRef = ::core::default::Default::default();
                        let mut_ref = &mut val;
                        {
                            decoder.decode_submessage_delimited(mut_ref)?;
                        };
                        if let (Err(_), false) = (
                            self.r#assets.pb_push(val),
                            decoder.ignore_repeated_cap_err,
                        ) {
                            return Err(::micropb::DecodeError::Capacity);
                        }
                    }
                    4u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#selected_pattern;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    5u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#pattern_count;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    10u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = loop {
                            if let ::core::option::Option::Some(variant) = &mut self
                                .r#sound
                            {
                                if let Layer_::Sound::Hesper(variant) = &mut *variant {
                                    break &mut *variant;
                                }
                            }
                            self.r#sound = ::core::option::Option::Some(
                                Layer_::Sound::Hesper(::core::default::Default::default()),
                            );
                        };
                        decoder.decode_submessage_delimited(mut_ref)?;
                    }
                    11u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = loop {
                            if let ::core::option::Option::Some(variant) = &mut self
                                .r#sound
                            {
                                if let Layer_::Sound::Selkie(variant) = &mut *variant {
                                    break &mut *variant;
                                }
                            }
                            self.r#sound = ::core::option::Option::Some(
                                Layer_::Sound::Selkie(::core::default::Default::default()),
                            );
                        };
                        decoder.decode_submessage_delimited(mut_ref)?;
                    }
                    12u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = loop {
                            if let ::core::option::Option::Some(variant) = &mut self
                                .r#sound
                            {
                                if let Layer_::Sound::Talos(variant) = &mut *variant {
                                    break &mut *variant;
                                }
                            }
                            self.r#sound = ::core::option::Option::Some(
                                Layer_::Sound::Talos(::core::default::Default::default()),
                            );
                        };
                        decoder.decode_submessage_delimited(mut_ref)?;
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Layer {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::micropb::const_map!(< Common as ::micropb::MessageEncode > ::MAX_SIZE,
                | size | ::micropb::size::sizeof_len_record(size)), | size | size +
                1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::micropb::const_map!(< Mpe as ::micropb::MessageEncode > ::MAX_SIZE, |
                size | ::micropb::size::sizeof_len_record(size)), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::micropb::const_map!(< AssetRef as ::micropb::MessageEncode >
                ::MAX_SIZE, | size | ::micropb::size::sizeof_len_record(size)), | size |
                (size + 1usize) * 4usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match 'oneof: {
                let mut max_size = 0;
                match ::micropb::const_map!(
                    ::micropb::const_map!(< Hesper as ::micropb::MessageEncode >
                    ::MAX_SIZE, | size | ::micropb::size::sizeof_len_record(size)), |
                    size | size + 1usize
                ) {
                    ::core::result::Result::Ok(size) => {
                        if size > max_size {
                            max_size = size;
                        }
                    }
                    ::core::result::Result::Err(err) => {
                        break 'oneof (::core::result::Result::<usize, _>::Err(err));
                    }
                }
                match ::micropb::const_map!(
                    ::micropb::const_map!(< Selkie as ::micropb::MessageEncode >
                    ::MAX_SIZE, | size | ::micropb::size::sizeof_len_record(size)), |
                    size | size + 1usize
                ) {
                    ::core::result::Result::Ok(size) => {
                        if size > max_size {
                            max_size = size;
                        }
                    }
                    ::core::result::Result::Err(err) => {
                        break 'oneof (::core::result::Result::<usize, _>::Err(err));
                    }
                }
                match ::micropb::const_map!(
                    ::micropb::const_map!(< Talos as ::micropb::MessageEncode >
                    ::MAX_SIZE, | size | ::micropb::size::sizeof_len_record(size)), |
                    size | size + 1usize
                ) {
                    ::core::result::Result::Ok(size) => {
                        if size > max_size {
                            max_size = size;
                        }
                    }
                    ::core::result::Result::Err(err) => {
                        break 'oneof (::core::result::Result::<usize, _>::Err(err));
                    }
                }
                ::core::result::Result::Ok(max_size)
            } {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                if let ::core::option::Option::Some(val_ref) = self.r#common() {
                    encoder.encode_varint32(10u32)?;
                    val_ref.encode_len_delimited(encoder)?;
                }
            }
            {
                if let ::core::option::Option::Some(val_ref) = self.r#mpe() {
                    encoder.encode_varint32(18u32)?;
                    val_ref.encode_len_delimited(encoder)?;
                }
            }
            {
                for (i, val_ref) in self.r#assets.iter().enumerate() {
                    encoder.encode_varint32(26u32)?;
                    val_ref.encode_len_delimited(encoder)?;
                }
            }
            {
                let val_ref = &self.r#selected_pattern;
                if *val_ref != 0 {
                    encoder.encode_varint32(32u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#pattern_count;
                if *val_ref != 0 {
                    encoder.encode_varint32(40u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            if let Some(oneof) = &self.r#sound {
                match &*oneof {
                    Layer_::Sound::Hesper(val_ref) => {
                        let val_ref = &*val_ref;
                        encoder.encode_varint32(82u32)?;
                        val_ref.encode_len_delimited(encoder)?;
                    }
                    Layer_::Sound::Selkie(val_ref) => {
                        let val_ref = &*val_ref;
                        encoder.encode_varint32(90u32)?;
                        val_ref.encode_len_delimited(encoder)?;
                    }
                    Layer_::Sound::Talos(val_ref) => {
                        let val_ref = &*val_ref;
                        encoder.encode_varint32(98u32)?;
                        val_ref.encode_len_delimited(encoder)?;
                    }
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                if let ::core::option::Option::Some(val_ref) = self.r#common() {
                    size
                        += 1usize
                            + ::micropb::size::sizeof_len_record(val_ref.compute_size());
                }
            }
            {
                if let ::core::option::Option::Some(val_ref) = self.r#mpe() {
                    size
                        += 1usize
                            + ::micropb::size::sizeof_len_record(val_ref.compute_size());
                }
            }
            {
                for (i, val_ref) in self.r#assets.iter().enumerate() {
                    size
                        += 1usize
                            + ::micropb::size::sizeof_len_record(val_ref.compute_size());
                }
            }
            {
                let val_ref = &self.r#selected_pattern;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#pattern_count;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            if let Some(oneof) = &self.r#sound {
                match &*oneof {
                    Layer_::Sound::Hesper(val_ref) => {
                        let val_ref = &*val_ref;
                        size
                            += 1usize
                                + ::micropb::size::sizeof_len_record(
                                    val_ref.compute_size(),
                                );
                    }
                    Layer_::Sound::Selkie(val_ref) => {
                        let val_ref = &*val_ref;
                        size
                            += 1usize
                                + ::micropb::size::sizeof_len_record(
                                    val_ref.compute_size(),
                                );
                    }
                    Layer_::Sound::Talos(val_ref) => {
                        let val_ref = &*val_ref;
                        size
                            += 1usize
                                + ::micropb::size::sizeof_len_record(
                                    val_ref.compute_size(),
                                );
                    }
                }
            }
            size
        }
    }
    /// Inner types for `Layer`
    pub mod Layer_ {
        #[derive(Debug, PartialEq, Clone)]
        pub enum Sound {
            Hesper(super::Hesper),
            Selkie(super::Selkie),
            Talos(super::Talos),
        }
        /// Compact bitfield for tracking presence of optional and message fields
        #[derive(Debug, Default, PartialEq, Clone, Copy)]
        pub struct _Hazzer([u8; 1]);
        impl _Hazzer {
            /// New hazzer with all fields set to off
            #[inline]
            pub const fn _new() -> Self {
                Self([0; 1])
            }
            /// Query presence of `common`
            #[inline]
            pub const fn r#common(&self) -> bool {
                (self.0[0] & 1) != 0
            }
            /// Set presence of `common`
            #[inline]
            pub const fn set_common(&mut self) -> &mut Self {
                let elem = &mut self.0[0];
                *elem |= 1;
                self
            }
            /// Clear presence of `common`
            #[inline]
            pub const fn clear_common(&mut self) -> &mut Self {
                let elem = &mut self.0[0];
                *elem &= !1;
                self
            }
            /// Builder method that sets the presence of `common`. Useful for initializing the Hazzer.
            #[inline]
            pub const fn init_common(mut self) -> Self {
                self.set_common();
                self
            }
            /// Query presence of `mpe`
            #[inline]
            pub const fn r#mpe(&self) -> bool {
                (self.0[0] & 2) != 0
            }
            /// Set presence of `mpe`
            #[inline]
            pub const fn set_mpe(&mut self) -> &mut Self {
                let elem = &mut self.0[0];
                *elem |= 2;
                self
            }
            /// Clear presence of `mpe`
            #[inline]
            pub const fn clear_mpe(&mut self) -> &mut Self {
                let elem = &mut self.0[0];
                *elem &= !2;
                self
            }
            /// Builder method that sets the presence of `mpe`. Useful for initializing the Hazzer.
            #[inline]
            pub const fn init_mpe(mut self) -> Self {
                self.set_mpe();
                self
            }
        }
    }
    /// A pattern that is not an empty one. Its rows follow it.
    #[derive(Debug, Default, PartialEq, Clone)]
    pub struct Pattern {
        pub r#layer: u32,
        pub r#index: u32,
        pub r#name: ::heapless::String<32>,
        pub r#loop_length: u32,
        pub r#free_rows: bool,
        pub r#run: u32,
        pub r#transpose: bool,
        /// 0 none, else 1 + the kind
        pub r#scale: u32,
        pub r#scale_root: u32,
        pub r#record_mode: u32,
    }
    impl Pattern {
        /// Return a reference to `layer`
        #[inline]
        pub fn r#layer(&self) -> &u32 {
            &self.r#layer
        }
        /// Return a mutable reference to `layer`
        #[inline]
        pub fn mut_layer(&mut self) -> &mut u32 {
            &mut self.r#layer
        }
        /// Set the value of `layer`
        #[inline]
        pub fn set_layer(&mut self, value: u32) -> &mut Self {
            self.r#layer = value.into();
            self
        }
        /// Builder method that sets the value of `layer`. Useful for initializing the message.
        #[inline]
        pub fn init_layer(mut self, value: u32) -> Self {
            self.r#layer = value.into();
            self
        }
        /// Return a reference to `index`
        #[inline]
        pub fn r#index(&self) -> &u32 {
            &self.r#index
        }
        /// Return a mutable reference to `index`
        #[inline]
        pub fn mut_index(&mut self) -> &mut u32 {
            &mut self.r#index
        }
        /// Set the value of `index`
        #[inline]
        pub fn set_index(&mut self, value: u32) -> &mut Self {
            self.r#index = value.into();
            self
        }
        /// Builder method that sets the value of `index`. Useful for initializing the message.
        #[inline]
        pub fn init_index(mut self, value: u32) -> Self {
            self.r#index = value.into();
            self
        }
        /// Return a reference to `name`
        #[inline]
        pub fn r#name(&self) -> &::heapless::String<32> {
            &self.r#name
        }
        /// Return a mutable reference to `name`
        #[inline]
        pub fn mut_name(&mut self) -> &mut ::heapless::String<32> {
            &mut self.r#name
        }
        /// Set the value of `name`
        #[inline]
        pub fn set_name(&mut self, value: ::heapless::String<32>) -> &mut Self {
            self.r#name = value.into();
            self
        }
        /// Builder method that sets the value of `name`. Useful for initializing the message.
        #[inline]
        pub fn init_name(mut self, value: ::heapless::String<32>) -> Self {
            self.r#name = value.into();
            self
        }
        /// Return a reference to `loop_length`
        #[inline]
        pub fn r#loop_length(&self) -> &u32 {
            &self.r#loop_length
        }
        /// Return a mutable reference to `loop_length`
        #[inline]
        pub fn mut_loop_length(&mut self) -> &mut u32 {
            &mut self.r#loop_length
        }
        /// Set the value of `loop_length`
        #[inline]
        pub fn set_loop_length(&mut self, value: u32) -> &mut Self {
            self.r#loop_length = value.into();
            self
        }
        /// Builder method that sets the value of `loop_length`. Useful for initializing the message.
        #[inline]
        pub fn init_loop_length(mut self, value: u32) -> Self {
            self.r#loop_length = value.into();
            self
        }
        /// Return a reference to `free_rows`
        #[inline]
        pub fn r#free_rows(&self) -> &bool {
            &self.r#free_rows
        }
        /// Return a mutable reference to `free_rows`
        #[inline]
        pub fn mut_free_rows(&mut self) -> &mut bool {
            &mut self.r#free_rows
        }
        /// Set the value of `free_rows`
        #[inline]
        pub fn set_free_rows(&mut self, value: bool) -> &mut Self {
            self.r#free_rows = value.into();
            self
        }
        /// Builder method that sets the value of `free_rows`. Useful for initializing the message.
        #[inline]
        pub fn init_free_rows(mut self, value: bool) -> Self {
            self.r#free_rows = value.into();
            self
        }
        /// Return a reference to `run`
        #[inline]
        pub fn r#run(&self) -> &u32 {
            &self.r#run
        }
        /// Return a mutable reference to `run`
        #[inline]
        pub fn mut_run(&mut self) -> &mut u32 {
            &mut self.r#run
        }
        /// Set the value of `run`
        #[inline]
        pub fn set_run(&mut self, value: u32) -> &mut Self {
            self.r#run = value.into();
            self
        }
        /// Builder method that sets the value of `run`. Useful for initializing the message.
        #[inline]
        pub fn init_run(mut self, value: u32) -> Self {
            self.r#run = value.into();
            self
        }
        /// Return a reference to `transpose`
        #[inline]
        pub fn r#transpose(&self) -> &bool {
            &self.r#transpose
        }
        /// Return a mutable reference to `transpose`
        #[inline]
        pub fn mut_transpose(&mut self) -> &mut bool {
            &mut self.r#transpose
        }
        /// Set the value of `transpose`
        #[inline]
        pub fn set_transpose(&mut self, value: bool) -> &mut Self {
            self.r#transpose = value.into();
            self
        }
        /// Builder method that sets the value of `transpose`. Useful for initializing the message.
        #[inline]
        pub fn init_transpose(mut self, value: bool) -> Self {
            self.r#transpose = value.into();
            self
        }
        /// Return a reference to `scale`
        #[inline]
        pub fn r#scale(&self) -> &u32 {
            &self.r#scale
        }
        /// Return a mutable reference to `scale`
        #[inline]
        pub fn mut_scale(&mut self) -> &mut u32 {
            &mut self.r#scale
        }
        /// Set the value of `scale`
        #[inline]
        pub fn set_scale(&mut self, value: u32) -> &mut Self {
            self.r#scale = value.into();
            self
        }
        /// Builder method that sets the value of `scale`. Useful for initializing the message.
        #[inline]
        pub fn init_scale(mut self, value: u32) -> Self {
            self.r#scale = value.into();
            self
        }
        /// Return a reference to `scale_root`
        #[inline]
        pub fn r#scale_root(&self) -> &u32 {
            &self.r#scale_root
        }
        /// Return a mutable reference to `scale_root`
        #[inline]
        pub fn mut_scale_root(&mut self) -> &mut u32 {
            &mut self.r#scale_root
        }
        /// Set the value of `scale_root`
        #[inline]
        pub fn set_scale_root(&mut self, value: u32) -> &mut Self {
            self.r#scale_root = value.into();
            self
        }
        /// Builder method that sets the value of `scale_root`. Useful for initializing the message.
        #[inline]
        pub fn init_scale_root(mut self, value: u32) -> Self {
            self.r#scale_root = value.into();
            self
        }
        /// Return a reference to `record_mode`
        #[inline]
        pub fn r#record_mode(&self) -> &u32 {
            &self.r#record_mode
        }
        /// Return a mutable reference to `record_mode`
        #[inline]
        pub fn mut_record_mode(&mut self) -> &mut u32 {
            &mut self.r#record_mode
        }
        /// Set the value of `record_mode`
        #[inline]
        pub fn set_record_mode(&mut self, value: u32) -> &mut Self {
            self.r#record_mode = value.into();
            self
        }
        /// Builder method that sets the value of `record_mode`. Useful for initializing the message.
        #[inline]
        pub fn init_record_mode(mut self, value: u32) -> Self {
            self.r#record_mode = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Pattern {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#layer;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    2u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#index;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    3u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#name;
                        {
                            decoder.decode_string(mut_ref)?;
                        };
                    }
                    4u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#loop_length;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    5u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#free_rows;
                        {
                            let val = decoder.decode_bool()?;
                            *mut_ref = val as _;
                        };
                    }
                    6u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#run;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    7u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#transpose;
                        {
                            let val = decoder.decode_bool()?;
                            *mut_ref = val as _;
                        };
                    }
                    8u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#scale;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    9u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#scale_root;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    10u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#record_mode;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Pattern {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(33usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(1usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(1usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#layer;
                if *val_ref != 0 {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#index;
                if *val_ref != 0 {
                    encoder.encode_varint32(16u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#name;
                if !val_ref.is_empty() {
                    encoder.encode_varint32(26u32)?;
                    encoder.encode_string(val_ref)?;
                }
            }
            {
                let val_ref = &self.r#loop_length;
                if *val_ref != 0 {
                    encoder.encode_varint32(32u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#free_rows;
                if *val_ref {
                    encoder.encode_varint32(40u32)?;
                    encoder.encode_bool(*val_ref)?;
                }
            }
            {
                let val_ref = &self.r#run;
                if *val_ref != 0 {
                    encoder.encode_varint32(48u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#transpose;
                if *val_ref {
                    encoder.encode_varint32(56u32)?;
                    encoder.encode_bool(*val_ref)?;
                }
            }
            {
                let val_ref = &self.r#scale;
                if *val_ref != 0 {
                    encoder.encode_varint32(64u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#scale_root;
                if *val_ref != 0 {
                    encoder.encode_varint32(72u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#record_mode;
                if *val_ref != 0 {
                    encoder.encode_varint32(80u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#layer;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#index;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#name;
                if !val_ref.is_empty() {
                    size += 1usize + ::micropb::size::sizeof_len_record(val_ref.len());
                }
            }
            {
                let val_ref = &self.r#loop_length;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#free_rows;
                if *val_ref {
                    size += 1usize + 1;
                }
            }
            {
                let val_ref = &self.r#run;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#transpose;
                if *val_ref {
                    size += 1usize + 1;
                }
            }
            {
                let val_ref = &self.r#scale;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#scale_root;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#record_mode;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            size
        }
    }
    /// A row of the pattern before it. A record holds at most 64 steps: a longer row
    /// goes on in a record with `first_step`, which has only steps.
    #[derive(Debug, Default, PartialEq, Clone)]
    pub struct Row {
        pub r#first_step: u32,
        /// 0 note, 1 gate, 2 parameter
        pub r#kind: u32,
        pub r#note: u32,
        pub r#fixed: bool,
        /// 0 off, 1 destination, 2 glide time of a row
        pub r#target: u32,
        pub r#target_index: u32,
        pub r#amount: i32,
        pub r#glide: i32,
        pub r#step_count: u32,
        pub r#rate: u32,
        pub r#feel: u32,
        pub r#direction: u32,
        pub r#swing: u32,
        pub r#muted: bool,
        pub r#step_format: u32,
        pub r#steps: ::heapless::Vec<u8, 600>,
    }
    impl Row {
        /// Return a reference to `first_step`
        #[inline]
        pub fn r#first_step(&self) -> &u32 {
            &self.r#first_step
        }
        /// Return a mutable reference to `first_step`
        #[inline]
        pub fn mut_first_step(&mut self) -> &mut u32 {
            &mut self.r#first_step
        }
        /// Set the value of `first_step`
        #[inline]
        pub fn set_first_step(&mut self, value: u32) -> &mut Self {
            self.r#first_step = value.into();
            self
        }
        /// Builder method that sets the value of `first_step`. Useful for initializing the message.
        #[inline]
        pub fn init_first_step(mut self, value: u32) -> Self {
            self.r#first_step = value.into();
            self
        }
        /// Return a reference to `kind`
        #[inline]
        pub fn r#kind(&self) -> &u32 {
            &self.r#kind
        }
        /// Return a mutable reference to `kind`
        #[inline]
        pub fn mut_kind(&mut self) -> &mut u32 {
            &mut self.r#kind
        }
        /// Set the value of `kind`
        #[inline]
        pub fn set_kind(&mut self, value: u32) -> &mut Self {
            self.r#kind = value.into();
            self
        }
        /// Builder method that sets the value of `kind`. Useful for initializing the message.
        #[inline]
        pub fn init_kind(mut self, value: u32) -> Self {
            self.r#kind = value.into();
            self
        }
        /// Return a reference to `note`
        #[inline]
        pub fn r#note(&self) -> &u32 {
            &self.r#note
        }
        /// Return a mutable reference to `note`
        #[inline]
        pub fn mut_note(&mut self) -> &mut u32 {
            &mut self.r#note
        }
        /// Set the value of `note`
        #[inline]
        pub fn set_note(&mut self, value: u32) -> &mut Self {
            self.r#note = value.into();
            self
        }
        /// Builder method that sets the value of `note`. Useful for initializing the message.
        #[inline]
        pub fn init_note(mut self, value: u32) -> Self {
            self.r#note = value.into();
            self
        }
        /// Return a reference to `fixed`
        #[inline]
        pub fn r#fixed(&self) -> &bool {
            &self.r#fixed
        }
        /// Return a mutable reference to `fixed`
        #[inline]
        pub fn mut_fixed(&mut self) -> &mut bool {
            &mut self.r#fixed
        }
        /// Set the value of `fixed`
        #[inline]
        pub fn set_fixed(&mut self, value: bool) -> &mut Self {
            self.r#fixed = value.into();
            self
        }
        /// Builder method that sets the value of `fixed`. Useful for initializing the message.
        #[inline]
        pub fn init_fixed(mut self, value: bool) -> Self {
            self.r#fixed = value.into();
            self
        }
        /// Return a reference to `target`
        #[inline]
        pub fn r#target(&self) -> &u32 {
            &self.r#target
        }
        /// Return a mutable reference to `target`
        #[inline]
        pub fn mut_target(&mut self) -> &mut u32 {
            &mut self.r#target
        }
        /// Set the value of `target`
        #[inline]
        pub fn set_target(&mut self, value: u32) -> &mut Self {
            self.r#target = value.into();
            self
        }
        /// Builder method that sets the value of `target`. Useful for initializing the message.
        #[inline]
        pub fn init_target(mut self, value: u32) -> Self {
            self.r#target = value.into();
            self
        }
        /// Return a reference to `target_index`
        #[inline]
        pub fn r#target_index(&self) -> &u32 {
            &self.r#target_index
        }
        /// Return a mutable reference to `target_index`
        #[inline]
        pub fn mut_target_index(&mut self) -> &mut u32 {
            &mut self.r#target_index
        }
        /// Set the value of `target_index`
        #[inline]
        pub fn set_target_index(&mut self, value: u32) -> &mut Self {
            self.r#target_index = value.into();
            self
        }
        /// Builder method that sets the value of `target_index`. Useful for initializing the message.
        #[inline]
        pub fn init_target_index(mut self, value: u32) -> Self {
            self.r#target_index = value.into();
            self
        }
        /// Return a reference to `amount`
        #[inline]
        pub fn r#amount(&self) -> &i32 {
            &self.r#amount
        }
        /// Return a mutable reference to `amount`
        #[inline]
        pub fn mut_amount(&mut self) -> &mut i32 {
            &mut self.r#amount
        }
        /// Set the value of `amount`
        #[inline]
        pub fn set_amount(&mut self, value: i32) -> &mut Self {
            self.r#amount = value.into();
            self
        }
        /// Builder method that sets the value of `amount`. Useful for initializing the message.
        #[inline]
        pub fn init_amount(mut self, value: i32) -> Self {
            self.r#amount = value.into();
            self
        }
        /// Return a reference to `glide`
        #[inline]
        pub fn r#glide(&self) -> &i32 {
            &self.r#glide
        }
        /// Return a mutable reference to `glide`
        #[inline]
        pub fn mut_glide(&mut self) -> &mut i32 {
            &mut self.r#glide
        }
        /// Set the value of `glide`
        #[inline]
        pub fn set_glide(&mut self, value: i32) -> &mut Self {
            self.r#glide = value.into();
            self
        }
        /// Builder method that sets the value of `glide`. Useful for initializing the message.
        #[inline]
        pub fn init_glide(mut self, value: i32) -> Self {
            self.r#glide = value.into();
            self
        }
        /// Return a reference to `step_count`
        #[inline]
        pub fn r#step_count(&self) -> &u32 {
            &self.r#step_count
        }
        /// Return a mutable reference to `step_count`
        #[inline]
        pub fn mut_step_count(&mut self) -> &mut u32 {
            &mut self.r#step_count
        }
        /// Set the value of `step_count`
        #[inline]
        pub fn set_step_count(&mut self, value: u32) -> &mut Self {
            self.r#step_count = value.into();
            self
        }
        /// Builder method that sets the value of `step_count`. Useful for initializing the message.
        #[inline]
        pub fn init_step_count(mut self, value: u32) -> Self {
            self.r#step_count = value.into();
            self
        }
        /// Return a reference to `rate`
        #[inline]
        pub fn r#rate(&self) -> &u32 {
            &self.r#rate
        }
        /// Return a mutable reference to `rate`
        #[inline]
        pub fn mut_rate(&mut self) -> &mut u32 {
            &mut self.r#rate
        }
        /// Set the value of `rate`
        #[inline]
        pub fn set_rate(&mut self, value: u32) -> &mut Self {
            self.r#rate = value.into();
            self
        }
        /// Builder method that sets the value of `rate`. Useful for initializing the message.
        #[inline]
        pub fn init_rate(mut self, value: u32) -> Self {
            self.r#rate = value.into();
            self
        }
        /// Return a reference to `feel`
        #[inline]
        pub fn r#feel(&self) -> &u32 {
            &self.r#feel
        }
        /// Return a mutable reference to `feel`
        #[inline]
        pub fn mut_feel(&mut self) -> &mut u32 {
            &mut self.r#feel
        }
        /// Set the value of `feel`
        #[inline]
        pub fn set_feel(&mut self, value: u32) -> &mut Self {
            self.r#feel = value.into();
            self
        }
        /// Builder method that sets the value of `feel`. Useful for initializing the message.
        #[inline]
        pub fn init_feel(mut self, value: u32) -> Self {
            self.r#feel = value.into();
            self
        }
        /// Return a reference to `direction`
        #[inline]
        pub fn r#direction(&self) -> &u32 {
            &self.r#direction
        }
        /// Return a mutable reference to `direction`
        #[inline]
        pub fn mut_direction(&mut self) -> &mut u32 {
            &mut self.r#direction
        }
        /// Set the value of `direction`
        #[inline]
        pub fn set_direction(&mut self, value: u32) -> &mut Self {
            self.r#direction = value.into();
            self
        }
        /// Builder method that sets the value of `direction`. Useful for initializing the message.
        #[inline]
        pub fn init_direction(mut self, value: u32) -> Self {
            self.r#direction = value.into();
            self
        }
        /// Return a reference to `swing`
        #[inline]
        pub fn r#swing(&self) -> &u32 {
            &self.r#swing
        }
        /// Return a mutable reference to `swing`
        #[inline]
        pub fn mut_swing(&mut self) -> &mut u32 {
            &mut self.r#swing
        }
        /// Set the value of `swing`
        #[inline]
        pub fn set_swing(&mut self, value: u32) -> &mut Self {
            self.r#swing = value.into();
            self
        }
        /// Builder method that sets the value of `swing`. Useful for initializing the message.
        #[inline]
        pub fn init_swing(mut self, value: u32) -> Self {
            self.r#swing = value.into();
            self
        }
        /// Return a reference to `muted`
        #[inline]
        pub fn r#muted(&self) -> &bool {
            &self.r#muted
        }
        /// Return a mutable reference to `muted`
        #[inline]
        pub fn mut_muted(&mut self) -> &mut bool {
            &mut self.r#muted
        }
        /// Set the value of `muted`
        #[inline]
        pub fn set_muted(&mut self, value: bool) -> &mut Self {
            self.r#muted = value.into();
            self
        }
        /// Builder method that sets the value of `muted`. Useful for initializing the message.
        #[inline]
        pub fn init_muted(mut self, value: bool) -> Self {
            self.r#muted = value.into();
            self
        }
        /// Return a reference to `step_format`
        #[inline]
        pub fn r#step_format(&self) -> &u32 {
            &self.r#step_format
        }
        /// Return a mutable reference to `step_format`
        #[inline]
        pub fn mut_step_format(&mut self) -> &mut u32 {
            &mut self.r#step_format
        }
        /// Set the value of `step_format`
        #[inline]
        pub fn set_step_format(&mut self, value: u32) -> &mut Self {
            self.r#step_format = value.into();
            self
        }
        /// Builder method that sets the value of `step_format`. Useful for initializing the message.
        #[inline]
        pub fn init_step_format(mut self, value: u32) -> Self {
            self.r#step_format = value.into();
            self
        }
        /// Return a reference to `steps`
        #[inline]
        pub fn r#steps(&self) -> &::heapless::Vec<u8, 600> {
            &self.r#steps
        }
        /// Return a mutable reference to `steps`
        #[inline]
        pub fn mut_steps(&mut self) -> &mut ::heapless::Vec<u8, 600> {
            &mut self.r#steps
        }
        /// Set the value of `steps`
        #[inline]
        pub fn set_steps(&mut self, value: ::heapless::Vec<u8, 600>) -> &mut Self {
            self.r#steps = value.into();
            self
        }
        /// Builder method that sets the value of `steps`. Useful for initializing the message.
        #[inline]
        pub fn init_steps(mut self, value: ::heapless::Vec<u8, 600>) -> Self {
            self.r#steps = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Row {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#first_step;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    2u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#kind;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    3u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#note;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    4u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#fixed;
                        {
                            let val = decoder.decode_bool()?;
                            *mut_ref = val as _;
                        };
                    }
                    5u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#target;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    6u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#target_index;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    7u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#amount;
                        {
                            let val = decoder.decode_sint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    8u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#glide;
                        {
                            let val = decoder.decode_sint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    9u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#step_count;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    10u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#rate;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    11u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#feel;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    12u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#direction;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    13u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#swing;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    14u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#muted;
                        {
                            let val = decoder.decode_bool()?;
                            *mut_ref = val as _;
                        };
                    }
                    16u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#step_format;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    17u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#steps;
                        {
                            decoder.decode_bytes(mut_ref)?;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Row {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(1usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(1usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 2usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(602usize), | size | size + 2usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#first_step;
                if *val_ref != 0 {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#kind;
                if *val_ref != 0 {
                    encoder.encode_varint32(16u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#note;
                if *val_ref != 0 {
                    encoder.encode_varint32(24u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#fixed;
                if *val_ref {
                    encoder.encode_varint32(32u32)?;
                    encoder.encode_bool(*val_ref)?;
                }
            }
            {
                let val_ref = &self.r#target;
                if *val_ref != 0 {
                    encoder.encode_varint32(40u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#target_index;
                if *val_ref != 0 {
                    encoder.encode_varint32(48u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#amount;
                if *val_ref != 0 {
                    encoder.encode_varint32(56u32)?;
                    encoder.encode_sint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#glide;
                if *val_ref != 0 {
                    encoder.encode_varint32(64u32)?;
                    encoder.encode_sint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#step_count;
                if *val_ref != 0 {
                    encoder.encode_varint32(72u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#rate;
                if *val_ref != 0 {
                    encoder.encode_varint32(80u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#feel;
                if *val_ref != 0 {
                    encoder.encode_varint32(88u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#direction;
                if *val_ref != 0 {
                    encoder.encode_varint32(96u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#swing;
                if *val_ref != 0 {
                    encoder.encode_varint32(104u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#muted;
                if *val_ref {
                    encoder.encode_varint32(112u32)?;
                    encoder.encode_bool(*val_ref)?;
                }
            }
            {
                let val_ref = &self.r#step_format;
                if *val_ref != 0 {
                    encoder.encode_varint32(128u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#steps;
                if !val_ref.is_empty() {
                    encoder.encode_varint32(138u32)?;
                    encoder.encode_bytes(val_ref)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#first_step;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#kind;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#note;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#fixed;
                if *val_ref {
                    size += 1usize + 1;
                }
            }
            {
                let val_ref = &self.r#target;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#target_index;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#amount;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_sint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#glide;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_sint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#step_count;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#rate;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#feel;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#direction;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#swing;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#muted;
                if *val_ref {
                    size += 1usize + 1;
                }
            }
            {
                let val_ref = &self.r#step_format;
                if *val_ref != 0 {
                    size += 2usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#steps;
                if !val_ref.is_empty() {
                    size += 2usize + ::micropb::size::sizeof_len_record(val_ref.len());
                }
            }
            size
        }
    }
    #[derive(Debug, Default, PartialEq, Clone, Copy)]
    pub struct End {
        /// CRC-32 of every byte before this record
        pub r#crc: u32,
    }
    impl End {
        /// Return a reference to `crc`
        #[inline]
        pub fn r#crc(&self) -> &u32 {
            &self.r#crc
        }
        /// Return a mutable reference to `crc`
        #[inline]
        pub fn mut_crc(&mut self) -> &mut u32 {
            &mut self.r#crc
        }
        /// Set the value of `crc`
        #[inline]
        pub fn set_crc(&mut self, value: u32) -> &mut Self {
            self.r#crc = value.into();
            self
        }
        /// Builder method that sets the value of `crc`. Useful for initializing the message.
        #[inline]
        pub fn init_crc(mut self, value: u32) -> Self {
            self.r#crc = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for End {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 5u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#crc;
                        {
                            let val = decoder.decode_fixed32()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for End {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(4usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#crc;
                if *val_ref != 0 {
                    encoder.encode_varint32(13u32)?;
                    encoder.encode_fixed32(*val_ref as _)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#crc;
                if *val_ref != 0 {
                    size += 1usize + 4;
                }
            }
            size
        }
    }
    #[derive(Debug, Default, PartialEq, Clone, Copy)]
    pub struct Hello {
        pub r#protocol: u32,
        /// bytes of the longest frame body the sender takes
        pub r#max_body: u32,
    }
    impl Hello {
        /// Return a reference to `protocol`
        #[inline]
        pub fn r#protocol(&self) -> &u32 {
            &self.r#protocol
        }
        /// Return a mutable reference to `protocol`
        #[inline]
        pub fn mut_protocol(&mut self) -> &mut u32 {
            &mut self.r#protocol
        }
        /// Set the value of `protocol`
        #[inline]
        pub fn set_protocol(&mut self, value: u32) -> &mut Self {
            self.r#protocol = value.into();
            self
        }
        /// Builder method that sets the value of `protocol`. Useful for initializing the message.
        #[inline]
        pub fn init_protocol(mut self, value: u32) -> Self {
            self.r#protocol = value.into();
            self
        }
        /// Return a reference to `max_body`
        #[inline]
        pub fn r#max_body(&self) -> &u32 {
            &self.r#max_body
        }
        /// Return a mutable reference to `max_body`
        #[inline]
        pub fn mut_max_body(&mut self) -> &mut u32 {
            &mut self.r#max_body
        }
        /// Set the value of `max_body`
        #[inline]
        pub fn set_max_body(&mut self, value: u32) -> &mut Self {
            self.r#max_body = value.into();
            self
        }
        /// Builder method that sets the value of `max_body`. Useful for initializing the message.
        #[inline]
        pub fn init_max_body(mut self, value: u32) -> Self {
            self.r#max_body = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Hello {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#protocol;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    2u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#max_body;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Hello {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#protocol;
                if *val_ref != 0 {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#max_body;
                if *val_ref != 0 {
                    encoder.encode_varint32(16u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#protocol;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#max_body;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            size
        }
    }
    #[derive(Debug, Default, PartialEq, Clone, Copy)]
    pub struct InstrumentInfo {
        pub r#id: u32,
        pub r#revision: u32,
        pub r#layers: u32,
        pub r#banks: u32,
        /// per bank
        pub r#slots: u32,
        /// the first ones, which are read-only
        pub r#factory_banks: u32,
    }
    impl InstrumentInfo {
        /// Return a reference to `id`
        #[inline]
        pub fn r#id(&self) -> &u32 {
            &self.r#id
        }
        /// Return a mutable reference to `id`
        #[inline]
        pub fn mut_id(&mut self) -> &mut u32 {
            &mut self.r#id
        }
        /// Set the value of `id`
        #[inline]
        pub fn set_id(&mut self, value: u32) -> &mut Self {
            self.r#id = value.into();
            self
        }
        /// Builder method that sets the value of `id`. Useful for initializing the message.
        #[inline]
        pub fn init_id(mut self, value: u32) -> Self {
            self.r#id = value.into();
            self
        }
        /// Return a reference to `revision`
        #[inline]
        pub fn r#revision(&self) -> &u32 {
            &self.r#revision
        }
        /// Return a mutable reference to `revision`
        #[inline]
        pub fn mut_revision(&mut self) -> &mut u32 {
            &mut self.r#revision
        }
        /// Set the value of `revision`
        #[inline]
        pub fn set_revision(&mut self, value: u32) -> &mut Self {
            self.r#revision = value.into();
            self
        }
        /// Builder method that sets the value of `revision`. Useful for initializing the message.
        #[inline]
        pub fn init_revision(mut self, value: u32) -> Self {
            self.r#revision = value.into();
            self
        }
        /// Return a reference to `layers`
        #[inline]
        pub fn r#layers(&self) -> &u32 {
            &self.r#layers
        }
        /// Return a mutable reference to `layers`
        #[inline]
        pub fn mut_layers(&mut self) -> &mut u32 {
            &mut self.r#layers
        }
        /// Set the value of `layers`
        #[inline]
        pub fn set_layers(&mut self, value: u32) -> &mut Self {
            self.r#layers = value.into();
            self
        }
        /// Builder method that sets the value of `layers`. Useful for initializing the message.
        #[inline]
        pub fn init_layers(mut self, value: u32) -> Self {
            self.r#layers = value.into();
            self
        }
        /// Return a reference to `banks`
        #[inline]
        pub fn r#banks(&self) -> &u32 {
            &self.r#banks
        }
        /// Return a mutable reference to `banks`
        #[inline]
        pub fn mut_banks(&mut self) -> &mut u32 {
            &mut self.r#banks
        }
        /// Set the value of `banks`
        #[inline]
        pub fn set_banks(&mut self, value: u32) -> &mut Self {
            self.r#banks = value.into();
            self
        }
        /// Builder method that sets the value of `banks`. Useful for initializing the message.
        #[inline]
        pub fn init_banks(mut self, value: u32) -> Self {
            self.r#banks = value.into();
            self
        }
        /// Return a reference to `slots`
        #[inline]
        pub fn r#slots(&self) -> &u32 {
            &self.r#slots
        }
        /// Return a mutable reference to `slots`
        #[inline]
        pub fn mut_slots(&mut self) -> &mut u32 {
            &mut self.r#slots
        }
        /// Set the value of `slots`
        #[inline]
        pub fn set_slots(&mut self, value: u32) -> &mut Self {
            self.r#slots = value.into();
            self
        }
        /// Builder method that sets the value of `slots`. Useful for initializing the message.
        #[inline]
        pub fn init_slots(mut self, value: u32) -> Self {
            self.r#slots = value.into();
            self
        }
        /// Return a reference to `factory_banks`
        #[inline]
        pub fn r#factory_banks(&self) -> &u32 {
            &self.r#factory_banks
        }
        /// Return a mutable reference to `factory_banks`
        #[inline]
        pub fn mut_factory_banks(&mut self) -> &mut u32 {
            &mut self.r#factory_banks
        }
        /// Set the value of `factory_banks`
        #[inline]
        pub fn set_factory_banks(&mut self, value: u32) -> &mut Self {
            self.r#factory_banks = value.into();
            self
        }
        /// Builder method that sets the value of `factory_banks`. Useful for initializing the message.
        #[inline]
        pub fn init_factory_banks(mut self, value: u32) -> Self {
            self.r#factory_banks = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for InstrumentInfo {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#id;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    2u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#revision;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    3u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#layers;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    4u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#banks;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    5u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#slots;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    6u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#factory_banks;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for InstrumentInfo {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#id;
                if *val_ref != 0 {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#revision;
                if *val_ref != 0 {
                    encoder.encode_varint32(16u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#layers;
                if *val_ref != 0 {
                    encoder.encode_varint32(24u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#banks;
                if *val_ref != 0 {
                    encoder.encode_varint32(32u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#slots;
                if *val_ref != 0 {
                    encoder.encode_varint32(40u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#factory_banks;
                if *val_ref != 0 {
                    encoder.encode_varint32(48u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#id;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#revision;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#layers;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#banks;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#slots;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#factory_banks;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            size
        }
    }
    #[derive(Debug, Default, PartialEq, Clone)]
    pub struct Capabilities {
        pub r#protocol: u32,
        pub r#name: ::heapless::String<32>,
        pub r#max_body: u32,
        /// the instrument that plays
        pub r#selected: u32,
        pub r#instruments: ::heapless::Vec<InstrumentInfo, 4>,
        /// it has a panel that can be used and seen from afar
        pub r#screen: bool,
    }
    impl Capabilities {
        /// Return a reference to `protocol`
        #[inline]
        pub fn r#protocol(&self) -> &u32 {
            &self.r#protocol
        }
        /// Return a mutable reference to `protocol`
        #[inline]
        pub fn mut_protocol(&mut self) -> &mut u32 {
            &mut self.r#protocol
        }
        /// Set the value of `protocol`
        #[inline]
        pub fn set_protocol(&mut self, value: u32) -> &mut Self {
            self.r#protocol = value.into();
            self
        }
        /// Builder method that sets the value of `protocol`. Useful for initializing the message.
        #[inline]
        pub fn init_protocol(mut self, value: u32) -> Self {
            self.r#protocol = value.into();
            self
        }
        /// Return a reference to `name`
        #[inline]
        pub fn r#name(&self) -> &::heapless::String<32> {
            &self.r#name
        }
        /// Return a mutable reference to `name`
        #[inline]
        pub fn mut_name(&mut self) -> &mut ::heapless::String<32> {
            &mut self.r#name
        }
        /// Set the value of `name`
        #[inline]
        pub fn set_name(&mut self, value: ::heapless::String<32>) -> &mut Self {
            self.r#name = value.into();
            self
        }
        /// Builder method that sets the value of `name`. Useful for initializing the message.
        #[inline]
        pub fn init_name(mut self, value: ::heapless::String<32>) -> Self {
            self.r#name = value.into();
            self
        }
        /// Return a reference to `max_body`
        #[inline]
        pub fn r#max_body(&self) -> &u32 {
            &self.r#max_body
        }
        /// Return a mutable reference to `max_body`
        #[inline]
        pub fn mut_max_body(&mut self) -> &mut u32 {
            &mut self.r#max_body
        }
        /// Set the value of `max_body`
        #[inline]
        pub fn set_max_body(&mut self, value: u32) -> &mut Self {
            self.r#max_body = value.into();
            self
        }
        /// Builder method that sets the value of `max_body`. Useful for initializing the message.
        #[inline]
        pub fn init_max_body(mut self, value: u32) -> Self {
            self.r#max_body = value.into();
            self
        }
        /// Return a reference to `selected`
        #[inline]
        pub fn r#selected(&self) -> &u32 {
            &self.r#selected
        }
        /// Return a mutable reference to `selected`
        #[inline]
        pub fn mut_selected(&mut self) -> &mut u32 {
            &mut self.r#selected
        }
        /// Set the value of `selected`
        #[inline]
        pub fn set_selected(&mut self, value: u32) -> &mut Self {
            self.r#selected = value.into();
            self
        }
        /// Builder method that sets the value of `selected`. Useful for initializing the message.
        #[inline]
        pub fn init_selected(mut self, value: u32) -> Self {
            self.r#selected = value.into();
            self
        }
        /// Return a reference to `screen`
        #[inline]
        pub fn r#screen(&self) -> &bool {
            &self.r#screen
        }
        /// Return a mutable reference to `screen`
        #[inline]
        pub fn mut_screen(&mut self) -> &mut bool {
            &mut self.r#screen
        }
        /// Set the value of `screen`
        #[inline]
        pub fn set_screen(&mut self, value: bool) -> &mut Self {
            self.r#screen = value.into();
            self
        }
        /// Builder method that sets the value of `screen`. Useful for initializing the message.
        #[inline]
        pub fn init_screen(mut self, value: bool) -> Self {
            self.r#screen = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Capabilities {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#protocol;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    2u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#name;
                        {
                            decoder.decode_string(mut_ref)?;
                        };
                    }
                    3u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#max_body;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    4u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#selected;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    5u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut val: InstrumentInfo = ::core::default::Default::default();
                        let mut_ref = &mut val;
                        {
                            decoder.decode_submessage_delimited(mut_ref)?;
                        };
                        if let (Err(_), false) = (
                            self.r#instruments.pb_push(val),
                            decoder.ignore_repeated_cap_err,
                        ) {
                            return Err(::micropb::DecodeError::Capacity);
                        }
                    }
                    6u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#screen;
                        {
                            let val = decoder.decode_bool()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Capabilities {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(33usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::micropb::const_map!(< InstrumentInfo as ::micropb::MessageEncode >
                ::MAX_SIZE, | size | ::micropb::size::sizeof_len_record(size)), | size |
                (size + 1usize) * 4usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(1usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#protocol;
                if *val_ref != 0 {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#name;
                if !val_ref.is_empty() {
                    encoder.encode_varint32(18u32)?;
                    encoder.encode_string(val_ref)?;
                }
            }
            {
                let val_ref = &self.r#max_body;
                if *val_ref != 0 {
                    encoder.encode_varint32(24u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#selected;
                if *val_ref != 0 {
                    encoder.encode_varint32(32u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                for (i, val_ref) in self.r#instruments.iter().enumerate() {
                    encoder.encode_varint32(42u32)?;
                    val_ref.encode_len_delimited(encoder)?;
                }
            }
            {
                let val_ref = &self.r#screen;
                if *val_ref {
                    encoder.encode_varint32(48u32)?;
                    encoder.encode_bool(*val_ref)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#protocol;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#name;
                if !val_ref.is_empty() {
                    size += 1usize + ::micropb::size::sizeof_len_record(val_ref.len());
                }
            }
            {
                let val_ref = &self.r#max_body;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#selected;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                for (i, val_ref) in self.r#instruments.iter().enumerate() {
                    size
                        += 1usize
                            + ::micropb::size::sizeof_len_record(val_ref.compute_size());
                }
            }
            {
                let val_ref = &self.r#screen;
                if *val_ref {
                    size += 1usize + 1;
                }
            }
            size
        }
    }
    /// Something done to the front panel.
    #[derive(Debug, Default, PartialEq, Clone, Copy)]
    pub struct Input {
        /// 1 turn, 2 press, 3 release, 4 hold, 5 value turn,
        pub r#control: u32,
        /// 6 value press, 7 value release, 8 transport, 9 shift
        ///
        /// value encoder, from 0
        pub r#encoder: u32,
        /// detents, or shift down
        pub r#amount: i32,
    }
    impl Input {
        /// Return a reference to `control`
        #[inline]
        pub fn r#control(&self) -> &u32 {
            &self.r#control
        }
        /// Return a mutable reference to `control`
        #[inline]
        pub fn mut_control(&mut self) -> &mut u32 {
            &mut self.r#control
        }
        /// Set the value of `control`
        #[inline]
        pub fn set_control(&mut self, value: u32) -> &mut Self {
            self.r#control = value.into();
            self
        }
        /// Builder method that sets the value of `control`. Useful for initializing the message.
        #[inline]
        pub fn init_control(mut self, value: u32) -> Self {
            self.r#control = value.into();
            self
        }
        /// Return a reference to `encoder`
        #[inline]
        pub fn r#encoder(&self) -> &u32 {
            &self.r#encoder
        }
        /// Return a mutable reference to `encoder`
        #[inline]
        pub fn mut_encoder(&mut self) -> &mut u32 {
            &mut self.r#encoder
        }
        /// Set the value of `encoder`
        #[inline]
        pub fn set_encoder(&mut self, value: u32) -> &mut Self {
            self.r#encoder = value.into();
            self
        }
        /// Builder method that sets the value of `encoder`. Useful for initializing the message.
        #[inline]
        pub fn init_encoder(mut self, value: u32) -> Self {
            self.r#encoder = value.into();
            self
        }
        /// Return a reference to `amount`
        #[inline]
        pub fn r#amount(&self) -> &i32 {
            &self.r#amount
        }
        /// Return a mutable reference to `amount`
        #[inline]
        pub fn mut_amount(&mut self) -> &mut i32 {
            &mut self.r#amount
        }
        /// Set the value of `amount`
        #[inline]
        pub fn set_amount(&mut self, value: i32) -> &mut Self {
            self.r#amount = value.into();
            self
        }
        /// Builder method that sets the value of `amount`. Useful for initializing the message.
        #[inline]
        pub fn init_amount(mut self, value: i32) -> Self {
            self.r#amount = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Input {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#control;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    2u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#encoder;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    3u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#amount;
                        {
                            let val = decoder.decode_sint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Input {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#control;
                if *val_ref != 0 {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#encoder;
                if *val_ref != 0 {
                    encoder.encode_varint32(16u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#amount;
                if *val_ref != 0 {
                    encoder.encode_varint32(24u32)?;
                    encoder.encode_sint32(*val_ref as _)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#control;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#encoder;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#amount;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_sint32(*val_ref as _);
                }
            }
            size
        }
    }
    /// Asks for the screen for a while.
    #[derive(Debug, Default, PartialEq, Clone, Copy)]
    pub struct Watch {
        /// the whole picture, not only what changes
        pub r#all: bool,
    }
    impl Watch {
        /// Return a reference to `all`
        #[inline]
        pub fn r#all(&self) -> &bool {
            &self.r#all
        }
        /// Return a mutable reference to `all`
        #[inline]
        pub fn mut_all(&mut self) -> &mut bool {
            &mut self.r#all
        }
        /// Set the value of `all`
        #[inline]
        pub fn set_all(&mut self, value: bool) -> &mut Self {
            self.r#all = value.into();
            self
        }
        /// Builder method that sets the value of `all`. Useful for initializing the message.
        #[inline]
        pub fn init_all(mut self, value: bool) -> Self {
            self.r#all = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Watch {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#all;
                        {
                            let val = decoder.decode_bool()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Watch {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(1usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#all;
                if *val_ref {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_bool(*val_ref)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#all;
                if *val_ref {
                    size += 1usize + 1;
                }
            }
            size
        }
    }
    /// A piece of a band of the screen, run-length encoded.
    #[derive(Debug, Default, PartialEq, Clone)]
    pub struct Screen {
        pub r#number: u32,
        pub r#top: u32,
        pub r#offset: u32,
        pub r#data: ::heapless::Vec<u8, 384>,
        pub r#last: bool,
    }
    impl Screen {
        /// Return a reference to `number`
        #[inline]
        pub fn r#number(&self) -> &u32 {
            &self.r#number
        }
        /// Return a mutable reference to `number`
        #[inline]
        pub fn mut_number(&mut self) -> &mut u32 {
            &mut self.r#number
        }
        /// Set the value of `number`
        #[inline]
        pub fn set_number(&mut self, value: u32) -> &mut Self {
            self.r#number = value.into();
            self
        }
        /// Builder method that sets the value of `number`. Useful for initializing the message.
        #[inline]
        pub fn init_number(mut self, value: u32) -> Self {
            self.r#number = value.into();
            self
        }
        /// Return a reference to `top`
        #[inline]
        pub fn r#top(&self) -> &u32 {
            &self.r#top
        }
        /// Return a mutable reference to `top`
        #[inline]
        pub fn mut_top(&mut self) -> &mut u32 {
            &mut self.r#top
        }
        /// Set the value of `top`
        #[inline]
        pub fn set_top(&mut self, value: u32) -> &mut Self {
            self.r#top = value.into();
            self
        }
        /// Builder method that sets the value of `top`. Useful for initializing the message.
        #[inline]
        pub fn init_top(mut self, value: u32) -> Self {
            self.r#top = value.into();
            self
        }
        /// Return a reference to `offset`
        #[inline]
        pub fn r#offset(&self) -> &u32 {
            &self.r#offset
        }
        /// Return a mutable reference to `offset`
        #[inline]
        pub fn mut_offset(&mut self) -> &mut u32 {
            &mut self.r#offset
        }
        /// Set the value of `offset`
        #[inline]
        pub fn set_offset(&mut self, value: u32) -> &mut Self {
            self.r#offset = value.into();
            self
        }
        /// Builder method that sets the value of `offset`. Useful for initializing the message.
        #[inline]
        pub fn init_offset(mut self, value: u32) -> Self {
            self.r#offset = value.into();
            self
        }
        /// Return a reference to `data`
        #[inline]
        pub fn r#data(&self) -> &::heapless::Vec<u8, 384> {
            &self.r#data
        }
        /// Return a mutable reference to `data`
        #[inline]
        pub fn mut_data(&mut self) -> &mut ::heapless::Vec<u8, 384> {
            &mut self.r#data
        }
        /// Set the value of `data`
        #[inline]
        pub fn set_data(&mut self, value: ::heapless::Vec<u8, 384>) -> &mut Self {
            self.r#data = value.into();
            self
        }
        /// Builder method that sets the value of `data`. Useful for initializing the message.
        #[inline]
        pub fn init_data(mut self, value: ::heapless::Vec<u8, 384>) -> Self {
            self.r#data = value.into();
            self
        }
        /// Return a reference to `last`
        #[inline]
        pub fn r#last(&self) -> &bool {
            &self.r#last
        }
        /// Return a mutable reference to `last`
        #[inline]
        pub fn mut_last(&mut self) -> &mut bool {
            &mut self.r#last
        }
        /// Set the value of `last`
        #[inline]
        pub fn set_last(&mut self, value: bool) -> &mut Self {
            self.r#last = value.into();
            self
        }
        /// Builder method that sets the value of `last`. Useful for initializing the message.
        #[inline]
        pub fn init_last(mut self, value: bool) -> Self {
            self.r#last = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Screen {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#number;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    2u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#top;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    3u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#offset;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    4u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#data;
                        {
                            decoder.decode_bytes(mut_ref)?;
                        };
                    }
                    5u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#last;
                        {
                            let val = decoder.decode_bool()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Screen {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(386usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(1usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#number;
                if *val_ref != 0 {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#top;
                if *val_ref != 0 {
                    encoder.encode_varint32(16u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#offset;
                if *val_ref != 0 {
                    encoder.encode_varint32(24u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#data;
                if !val_ref.is_empty() {
                    encoder.encode_varint32(34u32)?;
                    encoder.encode_bytes(val_ref)?;
                }
            }
            {
                let val_ref = &self.r#last;
                if *val_ref {
                    encoder.encode_varint32(40u32)?;
                    encoder.encode_bool(*val_ref)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#number;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#top;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#offset;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#data;
                if !val_ref.is_empty() {
                    size += 1usize + ::micropb::size::sizeof_len_record(val_ref.len());
                }
            }
            {
                let val_ref = &self.r#last;
                if *val_ref {
                    size += 1usize + 1;
                }
            }
            size
        }
    }
    #[derive(Debug, Default, PartialEq, Clone, Copy)]
    pub struct Address {
        /// 1 the edit buffer, 2 a stored program
        pub r#place: u32,
        pub r#bank: u32,
        pub r#slot: u32,
    }
    impl Address {
        /// Return a reference to `place`
        #[inline]
        pub fn r#place(&self) -> &u32 {
            &self.r#place
        }
        /// Return a mutable reference to `place`
        #[inline]
        pub fn mut_place(&mut self) -> &mut u32 {
            &mut self.r#place
        }
        /// Set the value of `place`
        #[inline]
        pub fn set_place(&mut self, value: u32) -> &mut Self {
            self.r#place = value.into();
            self
        }
        /// Builder method that sets the value of `place`. Useful for initializing the message.
        #[inline]
        pub fn init_place(mut self, value: u32) -> Self {
            self.r#place = value.into();
            self
        }
        /// Return a reference to `bank`
        #[inline]
        pub fn r#bank(&self) -> &u32 {
            &self.r#bank
        }
        /// Return a mutable reference to `bank`
        #[inline]
        pub fn mut_bank(&mut self) -> &mut u32 {
            &mut self.r#bank
        }
        /// Set the value of `bank`
        #[inline]
        pub fn set_bank(&mut self, value: u32) -> &mut Self {
            self.r#bank = value.into();
            self
        }
        /// Builder method that sets the value of `bank`. Useful for initializing the message.
        #[inline]
        pub fn init_bank(mut self, value: u32) -> Self {
            self.r#bank = value.into();
            self
        }
        /// Return a reference to `slot`
        #[inline]
        pub fn r#slot(&self) -> &u32 {
            &self.r#slot
        }
        /// Return a mutable reference to `slot`
        #[inline]
        pub fn mut_slot(&mut self) -> &mut u32 {
            &mut self.r#slot
        }
        /// Set the value of `slot`
        #[inline]
        pub fn set_slot(&mut self, value: u32) -> &mut Self {
            self.r#slot = value.into();
            self
        }
        /// Builder method that sets the value of `slot`. Useful for initializing the message.
        #[inline]
        pub fn init_slot(mut self, value: u32) -> Self {
            self.r#slot = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Address {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#place;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    2u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#bank;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    3u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#slot;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Address {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#place;
                if *val_ref != 0 {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#bank;
                if *val_ref != 0 {
                    encoder.encode_varint32(16u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#slot;
                if *val_ref != 0 {
                    encoder.encode_varint32(24u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#place;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#bank;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#slot;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            size
        }
    }
    #[derive(Debug, Default, Clone, Copy)]
    pub struct Begin {
        /// *Note:* The presence of this field is tracked separately in the `_has` field. It's recommended to access this field via the accessor rather than directly.
        pub r#address: Address,
        pub r#length: u32,
        /// CRC-32 of the whole object
        pub r#crc: u32,
        /// bytes of each block but the last
        pub r#block: u32,
        /// Tracks presence of optional and message fields
        pub _has: Begin_::_Hazzer,
    }
    impl ::core::cmp::PartialEq for Begin {
        fn eq(&self, other: &Self) -> bool {
            let mut ret = true;
            ret &= (self.r#address() == other.r#address());
            ret &= (self.r#length == other.r#length);
            ret &= (self.r#crc == other.r#crc);
            ret &= (self.r#block == other.r#block);
            ret
        }
    }
    impl Begin {
        /// Return a reference to `address` as an `Option`
        #[inline]
        pub fn r#address(&self) -> ::core::option::Option<&Address> {
            self._has.r#address().then_some(&self.r#address)
        }
        /// Set the value and presence of `address`
        #[inline]
        pub fn set_address(&mut self, value: Address) -> &mut Self {
            self._has.set_address();
            self.r#address = value.into();
            self
        }
        /// Return a mutable reference to `address` as an `Option`
        #[inline]
        pub fn mut_address(&mut self) -> ::core::option::Option<&mut Address> {
            self._has.r#address().then_some(&mut self.r#address)
        }
        /// Clear the presence of `address`
        #[inline]
        pub fn clear_address(&mut self) -> &mut Self {
            self._has.clear_address();
            self
        }
        /// Take the value of `address` and clear its presence
        #[inline]
        pub fn take_address(&mut self) -> ::core::option::Option<Address> {
            let val = self
                ._has
                .r#address()
                .then(|| ::core::mem::take(&mut self.r#address));
            self._has.clear_address();
            val
        }
        /// Builder method that sets the value of `address`. Useful for initializing the message.
        #[inline]
        pub fn init_address(mut self, value: Address) -> Self {
            self.set_address(value);
            self
        }
        /// Return a reference to `length`
        #[inline]
        pub fn r#length(&self) -> &u32 {
            &self.r#length
        }
        /// Return a mutable reference to `length`
        #[inline]
        pub fn mut_length(&mut self) -> &mut u32 {
            &mut self.r#length
        }
        /// Set the value of `length`
        #[inline]
        pub fn set_length(&mut self, value: u32) -> &mut Self {
            self.r#length = value.into();
            self
        }
        /// Builder method that sets the value of `length`. Useful for initializing the message.
        #[inline]
        pub fn init_length(mut self, value: u32) -> Self {
            self.r#length = value.into();
            self
        }
        /// Return a reference to `crc`
        #[inline]
        pub fn r#crc(&self) -> &u32 {
            &self.r#crc
        }
        /// Return a mutable reference to `crc`
        #[inline]
        pub fn mut_crc(&mut self) -> &mut u32 {
            &mut self.r#crc
        }
        /// Set the value of `crc`
        #[inline]
        pub fn set_crc(&mut self, value: u32) -> &mut Self {
            self.r#crc = value.into();
            self
        }
        /// Builder method that sets the value of `crc`. Useful for initializing the message.
        #[inline]
        pub fn init_crc(mut self, value: u32) -> Self {
            self.r#crc = value.into();
            self
        }
        /// Return a reference to `block`
        #[inline]
        pub fn r#block(&self) -> &u32 {
            &self.r#block
        }
        /// Return a mutable reference to `block`
        #[inline]
        pub fn mut_block(&mut self) -> &mut u32 {
            &mut self.r#block
        }
        /// Set the value of `block`
        #[inline]
        pub fn set_block(&mut self, value: u32) -> &mut Self {
            self.r#block = value.into();
            self
        }
        /// Builder method that sets the value of `block`. Useful for initializing the message.
        #[inline]
        pub fn init_block(mut self, value: u32) -> Self {
            self.r#block = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Begin {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#address;
                        {
                            decoder.decode_submessage_delimited(mut_ref)?;
                        };
                        self._has.set_address();
                    }
                    2u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#length;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    3u32 => {
                        if tag.wire_type() != 5u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#crc;
                        {
                            let val = decoder.decode_fixed32()?;
                            *mut_ref = val as _;
                        };
                    }
                    4u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#block;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Begin {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::micropb::const_map!(< Address as ::micropb::MessageEncode > ::MAX_SIZE,
                | size | ::micropb::size::sizeof_len_record(size)), | size | size +
                1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(4usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                if let ::core::option::Option::Some(val_ref) = self.r#address() {
                    encoder.encode_varint32(10u32)?;
                    val_ref.encode_len_delimited(encoder)?;
                }
            }
            {
                let val_ref = &self.r#length;
                if *val_ref != 0 {
                    encoder.encode_varint32(16u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#crc;
                if *val_ref != 0 {
                    encoder.encode_varint32(29u32)?;
                    encoder.encode_fixed32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#block;
                if *val_ref != 0 {
                    encoder.encode_varint32(32u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                if let ::core::option::Option::Some(val_ref) = self.r#address() {
                    size
                        += 1usize
                            + ::micropb::size::sizeof_len_record(val_ref.compute_size());
                }
            }
            {
                let val_ref = &self.r#length;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#crc;
                if *val_ref != 0 {
                    size += 1usize + 4;
                }
            }
            {
                let val_ref = &self.r#block;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            size
        }
    }
    /// Inner types for `Begin`
    pub mod Begin_ {
        /// Compact bitfield for tracking presence of optional and message fields
        #[derive(Debug, Default, PartialEq, Clone, Copy)]
        pub struct _Hazzer([u8; 1]);
        impl _Hazzer {
            /// New hazzer with all fields set to off
            #[inline]
            pub const fn _new() -> Self {
                Self([0; 1])
            }
            /// Query presence of `address`
            #[inline]
            pub const fn r#address(&self) -> bool {
                (self.0[0] & 1) != 0
            }
            /// Set presence of `address`
            #[inline]
            pub const fn set_address(&mut self) -> &mut Self {
                let elem = &mut self.0[0];
                *elem |= 1;
                self
            }
            /// Clear presence of `address`
            #[inline]
            pub const fn clear_address(&mut self) -> &mut Self {
                let elem = &mut self.0[0];
                *elem &= !1;
                self
            }
            /// Builder method that sets the presence of `address`. Useful for initializing the Hazzer.
            #[inline]
            pub const fn init_address(mut self) -> Self {
                self.set_address();
                self
            }
        }
    }
    #[derive(Debug, Default, PartialEq, Clone, Copy)]
    pub struct Progress {
        /// the first block not yet received
        pub r#next: u32,
    }
    impl Progress {
        /// Return a reference to `next`
        #[inline]
        pub fn r#next(&self) -> &u32 {
            &self.r#next
        }
        /// Return a mutable reference to `next`
        #[inline]
        pub fn mut_next(&mut self) -> &mut u32 {
            &mut self.r#next
        }
        /// Set the value of `next`
        #[inline]
        pub fn set_next(&mut self, value: u32) -> &mut Self {
            self.r#next = value.into();
            self
        }
        /// Builder method that sets the value of `next`. Useful for initializing the message.
        #[inline]
        pub fn init_next(mut self, value: u32) -> Self {
            self.r#next = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Progress {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#next;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Progress {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#next;
                if *val_ref != 0 {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#next;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            size
        }
    }
    #[derive(Debug, Default, PartialEq, Clone, Copy)]
    pub struct Outcome {
        pub r#code: u32,
    }
    impl Outcome {
        /// Return a reference to `code`
        #[inline]
        pub fn r#code(&self) -> &u32 {
            &self.r#code
        }
        /// Return a mutable reference to `code`
        #[inline]
        pub fn mut_code(&mut self) -> &mut u32 {
            &mut self.r#code
        }
        /// Set the value of `code`
        #[inline]
        pub fn set_code(&mut self, value: u32) -> &mut Self {
            self.r#code = value.into();
            self
        }
        /// Builder method that sets the value of `code`. Useful for initializing the message.
        #[inline]
        pub fn init_code(mut self, value: u32) -> Self {
            self.r#code = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Outcome {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#code;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Outcome {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#code;
                if *val_ref != 0 {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#code;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            size
        }
    }
    #[derive(Debug, Default, PartialEq, Clone, Copy)]
    pub struct Bank {
        pub r#bank: u32,
    }
    impl Bank {
        /// Return a reference to `bank`
        #[inline]
        pub fn r#bank(&self) -> &u32 {
            &self.r#bank
        }
        /// Return a mutable reference to `bank`
        #[inline]
        pub fn mut_bank(&mut self) -> &mut u32 {
            &mut self.r#bank
        }
        /// Set the value of `bank`
        #[inline]
        pub fn set_bank(&mut self, value: u32) -> &mut Self {
            self.r#bank = value.into();
            self
        }
        /// Builder method that sets the value of `bank`. Useful for initializing the message.
        #[inline]
        pub fn init_bank(mut self, value: u32) -> Self {
            self.r#bank = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Bank {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#bank;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Bank {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#bank;
                if *val_ref != 0 {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#bank;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            size
        }
    }
    #[derive(Debug, Default, PartialEq, Clone)]
    pub struct Entry {
        pub r#bank: u32,
        pub r#slot: u32,
        pub r#name: ::heapless::String<32>,
        pub r#empty: bool,
    }
    impl Entry {
        /// Return a reference to `bank`
        #[inline]
        pub fn r#bank(&self) -> &u32 {
            &self.r#bank
        }
        /// Return a mutable reference to `bank`
        #[inline]
        pub fn mut_bank(&mut self) -> &mut u32 {
            &mut self.r#bank
        }
        /// Set the value of `bank`
        #[inline]
        pub fn set_bank(&mut self, value: u32) -> &mut Self {
            self.r#bank = value.into();
            self
        }
        /// Builder method that sets the value of `bank`. Useful for initializing the message.
        #[inline]
        pub fn init_bank(mut self, value: u32) -> Self {
            self.r#bank = value.into();
            self
        }
        /// Return a reference to `slot`
        #[inline]
        pub fn r#slot(&self) -> &u32 {
            &self.r#slot
        }
        /// Return a mutable reference to `slot`
        #[inline]
        pub fn mut_slot(&mut self) -> &mut u32 {
            &mut self.r#slot
        }
        /// Set the value of `slot`
        #[inline]
        pub fn set_slot(&mut self, value: u32) -> &mut Self {
            self.r#slot = value.into();
            self
        }
        /// Builder method that sets the value of `slot`. Useful for initializing the message.
        #[inline]
        pub fn init_slot(mut self, value: u32) -> Self {
            self.r#slot = value.into();
            self
        }
        /// Return a reference to `name`
        #[inline]
        pub fn r#name(&self) -> &::heapless::String<32> {
            &self.r#name
        }
        /// Return a mutable reference to `name`
        #[inline]
        pub fn mut_name(&mut self) -> &mut ::heapless::String<32> {
            &mut self.r#name
        }
        /// Set the value of `name`
        #[inline]
        pub fn set_name(&mut self, value: ::heapless::String<32>) -> &mut Self {
            self.r#name = value.into();
            self
        }
        /// Builder method that sets the value of `name`. Useful for initializing the message.
        #[inline]
        pub fn init_name(mut self, value: ::heapless::String<32>) -> Self {
            self.r#name = value.into();
            self
        }
        /// Return a reference to `empty`
        #[inline]
        pub fn r#empty(&self) -> &bool {
            &self.r#empty
        }
        /// Return a mutable reference to `empty`
        #[inline]
        pub fn mut_empty(&mut self) -> &mut bool {
            &mut self.r#empty
        }
        /// Set the value of `empty`
        #[inline]
        pub fn set_empty(&mut self, value: bool) -> &mut Self {
            self.r#empty = value.into();
            self
        }
        /// Builder method that sets the value of `empty`. Useful for initializing the message.
        #[inline]
        pub fn init_empty(mut self, value: bool) -> Self {
            self.r#empty = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Entry {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#bank;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    2u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#slot;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    3u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#name;
                        {
                            decoder.decode_string(mut_ref)?;
                        };
                    }
                    4u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#empty;
                        {
                            let val = decoder.decode_bool()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Entry {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(33usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(1usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#bank;
                if *val_ref != 0 {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#slot;
                if *val_ref != 0 {
                    encoder.encode_varint32(16u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#name;
                if !val_ref.is_empty() {
                    encoder.encode_varint32(26u32)?;
                    encoder.encode_string(val_ref)?;
                }
            }
            {
                let val_ref = &self.r#empty;
                if *val_ref {
                    encoder.encode_varint32(32u32)?;
                    encoder.encode_bool(*val_ref)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#bank;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#slot;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#name;
                if !val_ref.is_empty() {
                    size += 1usize + ::micropb::size::sizeof_len_record(val_ref.len());
                }
            }
            {
                let val_ref = &self.r#empty;
                if *val_ref {
                    size += 1usize + 1;
                }
            }
            size
        }
    }
    /// A value of the edit buffer that changed, either way.
    #[derive(Debug, Default, PartialEq, Clone, Copy)]
    pub struct Edit {
        /// counts the device's reports
        pub r#revision: u32,
        pub r#layer: u32,
        /// in the instrument's list of values
        pub r#position: u32,
        pub r#value: f32,
    }
    impl Edit {
        /// Return a reference to `revision`
        #[inline]
        pub fn r#revision(&self) -> &u32 {
            &self.r#revision
        }
        /// Return a mutable reference to `revision`
        #[inline]
        pub fn mut_revision(&mut self) -> &mut u32 {
            &mut self.r#revision
        }
        /// Set the value of `revision`
        #[inline]
        pub fn set_revision(&mut self, value: u32) -> &mut Self {
            self.r#revision = value.into();
            self
        }
        /// Builder method that sets the value of `revision`. Useful for initializing the message.
        #[inline]
        pub fn init_revision(mut self, value: u32) -> Self {
            self.r#revision = value.into();
            self
        }
        /// Return a reference to `layer`
        #[inline]
        pub fn r#layer(&self) -> &u32 {
            &self.r#layer
        }
        /// Return a mutable reference to `layer`
        #[inline]
        pub fn mut_layer(&mut self) -> &mut u32 {
            &mut self.r#layer
        }
        /// Set the value of `layer`
        #[inline]
        pub fn set_layer(&mut self, value: u32) -> &mut Self {
            self.r#layer = value.into();
            self
        }
        /// Builder method that sets the value of `layer`. Useful for initializing the message.
        #[inline]
        pub fn init_layer(mut self, value: u32) -> Self {
            self.r#layer = value.into();
            self
        }
        /// Return a reference to `position`
        #[inline]
        pub fn r#position(&self) -> &u32 {
            &self.r#position
        }
        /// Return a mutable reference to `position`
        #[inline]
        pub fn mut_position(&mut self) -> &mut u32 {
            &mut self.r#position
        }
        /// Set the value of `position`
        #[inline]
        pub fn set_position(&mut self, value: u32) -> &mut Self {
            self.r#position = value.into();
            self
        }
        /// Builder method that sets the value of `position`. Useful for initializing the message.
        #[inline]
        pub fn init_position(mut self, value: u32) -> Self {
            self.r#position = value.into();
            self
        }
        /// Return a reference to `value`
        #[inline]
        pub fn r#value(&self) -> &f32 {
            &self.r#value
        }
        /// Return a mutable reference to `value`
        #[inline]
        pub fn mut_value(&mut self) -> &mut f32 {
            &mut self.r#value
        }
        /// Set the value of `value`
        #[inline]
        pub fn set_value(&mut self, value: f32) -> &mut Self {
            self.r#value = value.into();
            self
        }
        /// Builder method that sets the value of `value`. Useful for initializing the message.
        #[inline]
        pub fn init_value(mut self, value: f32) -> Self {
            self.r#value = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Edit {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#revision;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    2u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#layer;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    3u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#position;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    4u32 => {
                        if tag.wire_type() != 5u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#value;
                        {
                            let val = decoder.decode_float()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Edit {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(4usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#revision;
                if *val_ref != 0 {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#layer;
                if *val_ref != 0 {
                    encoder.encode_varint32(16u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#position;
                if *val_ref != 0 {
                    encoder.encode_varint32(24u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#value;
                if *val_ref != 0.0 {
                    encoder.encode_varint32(37u32)?;
                    encoder.encode_float(*val_ref)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#revision;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#layer;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#position;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#value;
                if *val_ref != 0.0 {
                    size += 1usize + 4;
                }
            }
            size
        }
    }
    /// The device's edit buffer changed in a way that no Edit tells.
    #[derive(Debug, Default, PartialEq, Clone, Copy)]
    pub struct Changed {
        pub r#revision: u32,
    }
    impl Changed {
        /// Return a reference to `revision`
        #[inline]
        pub fn r#revision(&self) -> &u32 {
            &self.r#revision
        }
        /// Return a mutable reference to `revision`
        #[inline]
        pub fn mut_revision(&mut self) -> &mut u32 {
            &mut self.r#revision
        }
        /// Set the value of `revision`
        #[inline]
        pub fn set_revision(&mut self, value: u32) -> &mut Self {
            self.r#revision = value.into();
            self
        }
        /// Builder method that sets the value of `revision`. Useful for initializing the message.
        #[inline]
        pub fn init_revision(mut self, value: u32) -> Self {
            self.r#revision = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Changed {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#revision;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Changed {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#revision;
                if *val_ref != 0 {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#revision;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            size
        }
    }
    /// A device's own settings.
    #[derive(Debug, Default, PartialEq, Clone)]
    pub struct Settings {
        /// the number it answers to
        pub r#device: u32,
        pub r#name: ::heapless::String<32>,
        /// MIDI channel from 1, 0 all
        pub r#channel: u32,
        pub r#multi_mode: bool,
        /// 0 its own, 1 USB
        pub r#output: u32,
        /// 0 off, 1 x2, 2 x4
        pub r#oversampling: u32,
    }
    impl Settings {
        /// Return a reference to `device`
        #[inline]
        pub fn r#device(&self) -> &u32 {
            &self.r#device
        }
        /// Return a mutable reference to `device`
        #[inline]
        pub fn mut_device(&mut self) -> &mut u32 {
            &mut self.r#device
        }
        /// Set the value of `device`
        #[inline]
        pub fn set_device(&mut self, value: u32) -> &mut Self {
            self.r#device = value.into();
            self
        }
        /// Builder method that sets the value of `device`. Useful for initializing the message.
        #[inline]
        pub fn init_device(mut self, value: u32) -> Self {
            self.r#device = value.into();
            self
        }
        /// Return a reference to `name`
        #[inline]
        pub fn r#name(&self) -> &::heapless::String<32> {
            &self.r#name
        }
        /// Return a mutable reference to `name`
        #[inline]
        pub fn mut_name(&mut self) -> &mut ::heapless::String<32> {
            &mut self.r#name
        }
        /// Set the value of `name`
        #[inline]
        pub fn set_name(&mut self, value: ::heapless::String<32>) -> &mut Self {
            self.r#name = value.into();
            self
        }
        /// Builder method that sets the value of `name`. Useful for initializing the message.
        #[inline]
        pub fn init_name(mut self, value: ::heapless::String<32>) -> Self {
            self.r#name = value.into();
            self
        }
        /// Return a reference to `channel`
        #[inline]
        pub fn r#channel(&self) -> &u32 {
            &self.r#channel
        }
        /// Return a mutable reference to `channel`
        #[inline]
        pub fn mut_channel(&mut self) -> &mut u32 {
            &mut self.r#channel
        }
        /// Set the value of `channel`
        #[inline]
        pub fn set_channel(&mut self, value: u32) -> &mut Self {
            self.r#channel = value.into();
            self
        }
        /// Builder method that sets the value of `channel`. Useful for initializing the message.
        #[inline]
        pub fn init_channel(mut self, value: u32) -> Self {
            self.r#channel = value.into();
            self
        }
        /// Return a reference to `multi_mode`
        #[inline]
        pub fn r#multi_mode(&self) -> &bool {
            &self.r#multi_mode
        }
        /// Return a mutable reference to `multi_mode`
        #[inline]
        pub fn mut_multi_mode(&mut self) -> &mut bool {
            &mut self.r#multi_mode
        }
        /// Set the value of `multi_mode`
        #[inline]
        pub fn set_multi_mode(&mut self, value: bool) -> &mut Self {
            self.r#multi_mode = value.into();
            self
        }
        /// Builder method that sets the value of `multi_mode`. Useful for initializing the message.
        #[inline]
        pub fn init_multi_mode(mut self, value: bool) -> Self {
            self.r#multi_mode = value.into();
            self
        }
        /// Return a reference to `output`
        #[inline]
        pub fn r#output(&self) -> &u32 {
            &self.r#output
        }
        /// Return a mutable reference to `output`
        #[inline]
        pub fn mut_output(&mut self) -> &mut u32 {
            &mut self.r#output
        }
        /// Set the value of `output`
        #[inline]
        pub fn set_output(&mut self, value: u32) -> &mut Self {
            self.r#output = value.into();
            self
        }
        /// Builder method that sets the value of `output`. Useful for initializing the message.
        #[inline]
        pub fn init_output(mut self, value: u32) -> Self {
            self.r#output = value.into();
            self
        }
        /// Return a reference to `oversampling`
        #[inline]
        pub fn r#oversampling(&self) -> &u32 {
            &self.r#oversampling
        }
        /// Return a mutable reference to `oversampling`
        #[inline]
        pub fn mut_oversampling(&mut self) -> &mut u32 {
            &mut self.r#oversampling
        }
        /// Set the value of `oversampling`
        #[inline]
        pub fn set_oversampling(&mut self, value: u32) -> &mut Self {
            self.r#oversampling = value.into();
            self
        }
        /// Builder method that sets the value of `oversampling`. Useful for initializing the message.
        #[inline]
        pub fn init_oversampling(mut self, value: u32) -> Self {
            self.r#oversampling = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Settings {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#device;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    2u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#name;
                        {
                            decoder.decode_string(mut_ref)?;
                        };
                    }
                    3u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#channel;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    4u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#multi_mode;
                        {
                            let val = decoder.decode_bool()?;
                            *mut_ref = val as _;
                        };
                    }
                    5u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#output;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    6u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#oversampling;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Settings {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(33usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(1usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#device;
                if *val_ref != 0 {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#name;
                if !val_ref.is_empty() {
                    encoder.encode_varint32(18u32)?;
                    encoder.encode_string(val_ref)?;
                }
            }
            {
                let val_ref = &self.r#channel;
                if *val_ref != 0 {
                    encoder.encode_varint32(24u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#multi_mode;
                if *val_ref {
                    encoder.encode_varint32(32u32)?;
                    encoder.encode_bool(*val_ref)?;
                }
            }
            {
                let val_ref = &self.r#output;
                if *val_ref != 0 {
                    encoder.encode_varint32(40u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#oversampling;
                if *val_ref != 0 {
                    encoder.encode_varint32(48u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#device;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#name;
                if !val_ref.is_empty() {
                    size += 1usize + ::micropb::size::sizeof_len_record(val_ref.len());
                }
            }
            {
                let val_ref = &self.r#channel;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#multi_mode;
                if *val_ref {
                    size += 1usize + 1;
                }
            }
            {
                let val_ref = &self.r#output;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#oversampling;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            size
        }
    }
    /// Changes one of them.
    #[derive(Debug, Default, PartialEq, Clone)]
    pub struct Set {
        /// 1 device, 2 name, then as the fields of Settings
        pub r#setting: u32,
        pub r#value: u32,
        pub r#text: ::heapless::String<32>,
    }
    impl Set {
        /// Return a reference to `setting`
        #[inline]
        pub fn r#setting(&self) -> &u32 {
            &self.r#setting
        }
        /// Return a mutable reference to `setting`
        #[inline]
        pub fn mut_setting(&mut self) -> &mut u32 {
            &mut self.r#setting
        }
        /// Set the value of `setting`
        #[inline]
        pub fn set_setting(&mut self, value: u32) -> &mut Self {
            self.r#setting = value.into();
            self
        }
        /// Builder method that sets the value of `setting`. Useful for initializing the message.
        #[inline]
        pub fn init_setting(mut self, value: u32) -> Self {
            self.r#setting = value.into();
            self
        }
        /// Return a reference to `value`
        #[inline]
        pub fn r#value(&self) -> &u32 {
            &self.r#value
        }
        /// Return a mutable reference to `value`
        #[inline]
        pub fn mut_value(&mut self) -> &mut u32 {
            &mut self.r#value
        }
        /// Set the value of `value`
        #[inline]
        pub fn set_value(&mut self, value: u32) -> &mut Self {
            self.r#value = value.into();
            self
        }
        /// Builder method that sets the value of `value`. Useful for initializing the message.
        #[inline]
        pub fn init_value(mut self, value: u32) -> Self {
            self.r#value = value.into();
            self
        }
        /// Return a reference to `text`
        #[inline]
        pub fn r#text(&self) -> &::heapless::String<32> {
            &self.r#text
        }
        /// Return a mutable reference to `text`
        #[inline]
        pub fn mut_text(&mut self) -> &mut ::heapless::String<32> {
            &mut self.r#text
        }
        /// Set the value of `text`
        #[inline]
        pub fn set_text(&mut self, value: ::heapless::String<32>) -> &mut Self {
            self.r#text = value.into();
            self
        }
        /// Builder method that sets the value of `text`. Useful for initializing the message.
        #[inline]
        pub fn init_text(mut self, value: ::heapless::String<32>) -> Self {
            self.r#text = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Set {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#setting;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    2u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#value;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    3u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#text;
                        {
                            decoder.decode_string(mut_ref)?;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Set {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(33usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#setting;
                if *val_ref != 0 {
                    encoder.encode_varint32(8u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#value;
                if *val_ref != 0 {
                    encoder.encode_varint32(16u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#text;
                if !val_ref.is_empty() {
                    encoder.encode_varint32(26u32)?;
                    encoder.encode_string(val_ref)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#setting;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#value;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#text;
                if !val_ref.is_empty() {
                    size += 1usize + ::micropb::size::sizeof_len_record(val_ref.len());
                }
            }
            size
        }
    }
    #[derive(Debug, Default, PartialEq, Clone)]
    pub struct Status {
        pub r#firmware: ::heapless::String<24>,
        /// percent of the audio's time
        pub r#load: u32,
        pub r#voices: u32,
        /// since it started
        pub r#overruns: u32,
        pub r#bank: u32,
        /// from 1, 0 for none
        pub r#program: u32,
        /// the last one
        pub r#error: ::heapless::String<96>,
    }
    impl Status {
        /// Return a reference to `firmware`
        #[inline]
        pub fn r#firmware(&self) -> &::heapless::String<24> {
            &self.r#firmware
        }
        /// Return a mutable reference to `firmware`
        #[inline]
        pub fn mut_firmware(&mut self) -> &mut ::heapless::String<24> {
            &mut self.r#firmware
        }
        /// Set the value of `firmware`
        #[inline]
        pub fn set_firmware(&mut self, value: ::heapless::String<24>) -> &mut Self {
            self.r#firmware = value.into();
            self
        }
        /// Builder method that sets the value of `firmware`. Useful for initializing the message.
        #[inline]
        pub fn init_firmware(mut self, value: ::heapless::String<24>) -> Self {
            self.r#firmware = value.into();
            self
        }
        /// Return a reference to `load`
        #[inline]
        pub fn r#load(&self) -> &u32 {
            &self.r#load
        }
        /// Return a mutable reference to `load`
        #[inline]
        pub fn mut_load(&mut self) -> &mut u32 {
            &mut self.r#load
        }
        /// Set the value of `load`
        #[inline]
        pub fn set_load(&mut self, value: u32) -> &mut Self {
            self.r#load = value.into();
            self
        }
        /// Builder method that sets the value of `load`. Useful for initializing the message.
        #[inline]
        pub fn init_load(mut self, value: u32) -> Self {
            self.r#load = value.into();
            self
        }
        /// Return a reference to `voices`
        #[inline]
        pub fn r#voices(&self) -> &u32 {
            &self.r#voices
        }
        /// Return a mutable reference to `voices`
        #[inline]
        pub fn mut_voices(&mut self) -> &mut u32 {
            &mut self.r#voices
        }
        /// Set the value of `voices`
        #[inline]
        pub fn set_voices(&mut self, value: u32) -> &mut Self {
            self.r#voices = value.into();
            self
        }
        /// Builder method that sets the value of `voices`. Useful for initializing the message.
        #[inline]
        pub fn init_voices(mut self, value: u32) -> Self {
            self.r#voices = value.into();
            self
        }
        /// Return a reference to `overruns`
        #[inline]
        pub fn r#overruns(&self) -> &u32 {
            &self.r#overruns
        }
        /// Return a mutable reference to `overruns`
        #[inline]
        pub fn mut_overruns(&mut self) -> &mut u32 {
            &mut self.r#overruns
        }
        /// Set the value of `overruns`
        #[inline]
        pub fn set_overruns(&mut self, value: u32) -> &mut Self {
            self.r#overruns = value.into();
            self
        }
        /// Builder method that sets the value of `overruns`. Useful for initializing the message.
        #[inline]
        pub fn init_overruns(mut self, value: u32) -> Self {
            self.r#overruns = value.into();
            self
        }
        /// Return a reference to `bank`
        #[inline]
        pub fn r#bank(&self) -> &u32 {
            &self.r#bank
        }
        /// Return a mutable reference to `bank`
        #[inline]
        pub fn mut_bank(&mut self) -> &mut u32 {
            &mut self.r#bank
        }
        /// Set the value of `bank`
        #[inline]
        pub fn set_bank(&mut self, value: u32) -> &mut Self {
            self.r#bank = value.into();
            self
        }
        /// Builder method that sets the value of `bank`. Useful for initializing the message.
        #[inline]
        pub fn init_bank(mut self, value: u32) -> Self {
            self.r#bank = value.into();
            self
        }
        /// Return a reference to `program`
        #[inline]
        pub fn r#program(&self) -> &u32 {
            &self.r#program
        }
        /// Return a mutable reference to `program`
        #[inline]
        pub fn mut_program(&mut self) -> &mut u32 {
            &mut self.r#program
        }
        /// Set the value of `program`
        #[inline]
        pub fn set_program(&mut self, value: u32) -> &mut Self {
            self.r#program = value.into();
            self
        }
        /// Builder method that sets the value of `program`. Useful for initializing the message.
        #[inline]
        pub fn init_program(mut self, value: u32) -> Self {
            self.r#program = value.into();
            self
        }
        /// Return a reference to `error`
        #[inline]
        pub fn r#error(&self) -> &::heapless::String<96> {
            &self.r#error
        }
        /// Return a mutable reference to `error`
        #[inline]
        pub fn mut_error(&mut self) -> &mut ::heapless::String<96> {
            &mut self.r#error
        }
        /// Set the value of `error`
        #[inline]
        pub fn set_error(&mut self, value: ::heapless::String<96>) -> &mut Self {
            self.r#error = value.into();
            self
        }
        /// Builder method that sets the value of `error`. Useful for initializing the message.
        #[inline]
        pub fn init_error(mut self, value: ::heapless::String<96>) -> Self {
            self.r#error = value.into();
            self
        }
    }
    impl ::micropb::MessageDecode for Status {
        fn decode<IMPL_MICROPB_READ: ::micropb::PbRead>(
            &mut self,
            decoder: &mut ::micropb::PbDecoder<IMPL_MICROPB_READ>,
            len: usize,
        ) -> Result<(), ::micropb::DecodeError<IMPL_MICROPB_READ::Error>> {
            use ::micropb::{PbBytes, PbString, PbVec, PbMap, FieldDecode};
            let before = decoder.bytes_read();
            while decoder.bytes_read() - before < len {
                let tag = decoder.decode_tag()?;
                match tag.field_num() {
                    0 => return Err(::micropb::DecodeError::ZeroField),
                    1u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#firmware;
                        {
                            decoder.decode_string(mut_ref)?;
                        };
                    }
                    2u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#load;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    3u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#voices;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    4u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#overruns;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    5u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#bank;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    6u32 => {
                        if tag.wire_type() != 0u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#program;
                        {
                            let val = decoder.decode_varint32()?;
                            *mut_ref = val as _;
                        };
                    }
                    7u32 => {
                        if tag.wire_type() != 2u8 {
                            return Err(::micropb::DecodeError::WrongWireType);
                        }
                        let mut_ref = &mut self.r#error;
                        {
                            decoder.decode_string(mut_ref)?;
                        };
                    }
                    _ => {
                        decoder.skip_wire_value(tag.wire_type())?;
                    }
                }
            }
            Ok(())
        }
    }
    impl ::micropb::MessageEncode for Status {
        const MAX_SIZE: ::core::result::Result<usize, &'static str> = 'msg: {
            let mut max_size = 0;
            match ::micropb::const_map!(
                ::core::result::Result::Ok(25usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(5usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            match ::micropb::const_map!(
                ::core::result::Result::Ok(97usize), | size | size + 1usize
            ) {
                ::core::result::Result::Ok(size) => {
                    max_size += size;
                }
                ::core::result::Result::Err(err) => {
                    break 'msg (::core::result::Result::<usize, _>::Err(err));
                }
            }
            ::core::result::Result::Ok(max_size)
        };
        fn encode<IMPL_MICROPB_WRITE: ::micropb::PbWrite>(
            &self,
            encoder: &mut ::micropb::PbEncoder<IMPL_MICROPB_WRITE>,
        ) -> Result<(), IMPL_MICROPB_WRITE::Error> {
            use ::micropb::{PbMap, FieldEncode};
            {
                let val_ref = &self.r#firmware;
                if !val_ref.is_empty() {
                    encoder.encode_varint32(10u32)?;
                    encoder.encode_string(val_ref)?;
                }
            }
            {
                let val_ref = &self.r#load;
                if *val_ref != 0 {
                    encoder.encode_varint32(16u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#voices;
                if *val_ref != 0 {
                    encoder.encode_varint32(24u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#overruns;
                if *val_ref != 0 {
                    encoder.encode_varint32(32u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#bank;
                if *val_ref != 0 {
                    encoder.encode_varint32(40u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#program;
                if *val_ref != 0 {
                    encoder.encode_varint32(48u32)?;
                    encoder.encode_varint32(*val_ref as _)?;
                }
            }
            {
                let val_ref = &self.r#error;
                if !val_ref.is_empty() {
                    encoder.encode_varint32(58u32)?;
                    encoder.encode_string(val_ref)?;
                }
            }
            Ok(())
        }
        fn compute_size(&self) -> usize {
            use ::micropb::{PbMap, FieldEncode};
            let mut size = 0;
            {
                let val_ref = &self.r#firmware;
                if !val_ref.is_empty() {
                    size += 1usize + ::micropb::size::sizeof_len_record(val_ref.len());
                }
            }
            {
                let val_ref = &self.r#load;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#voices;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#overruns;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#bank;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#program;
                if *val_ref != 0 {
                    size += 1usize + ::micropb::size::sizeof_varint32(*val_ref as _);
                }
            }
            {
                let val_ref = &self.r#error;
                if !val_ref.is_empty() {
                    size += 1usize + ::micropb::size::sizeof_len_record(val_ref.len());
                }
            }
            size
        }
    }
}
