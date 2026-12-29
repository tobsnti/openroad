extern crate core;

use proc_macro::TokenStream;

use darling::{FromAttributes, FromDeriveInput};
use proc_macro_error::{abort, proc_macro_error};
use quote::{quote, ToTokens};
use syn::spanned::Spanned;
use syn::{
    parse_macro_input, DeriveInput, Expr, Field, GenericArgument, PathArguments, Type, Variant,
};

use crate::deserialize::deserialize;
use crate::serialize::serialize;
use crate::size::size;

mod deserialize;
mod row;
mod serialize;
mod size;

pub(crate) const DEFAULT_LIST_TYPE: &str = "length";

#[derive(FromAttributes)]
#[darling(attributes(sro_packet))]
pub(crate) struct PacketFieldArgs {
    list_type: Option<String>,
    size_field: Option<String>,
    size: Option<usize>,
    value: Option<usize>,
    when: Option<String>,
    /// `#[sro_packet(other)]` on one enum variant: it is read for every value
    /// that has no variant of its own, instead of failing with
    /// `UnknownVariation`. Its first field holds that value; the rest read as
    /// in any variant. This is for kinds the original reads that openroad
    /// does not model one by one: they are read the original's way rather
    /// than dropped, so the frame is consumed whole and a consumer still sees
    /// which kind came.
    #[darling(default)]
    other: bool,
    /// The most entries a list holds, or `none` with a `reason`; every list
    /// states one of them (`deserialize::bound`).
    max: Option<Expr>,
    reason: Option<String>,
}

#[derive(FromDeriveInput)]
#[darling(attributes(sro_packet))]
pub(crate) struct PacketArgs {
    size: Option<usize>,
}

/// A derive that emits nothing: `packets` stands it in for bevy's `Message`
/// when it is built without bevy, so every `#[derive(Message)]` stays as is.
#[proc_macro_derive(NoMessage)]
pub fn derive_no_message(_input: TokenStream) -> TokenStream {
    TokenStream::new()
}

/// `sro_textdata::Row` from the fields of a struct; see `row.rs`.
#[proc_macro_derive(Row, attributes(row))]
pub fn derive_row(input: TokenStream) -> TokenStream {
    row::derive(parse_macro_input!(input))
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[proc_macro_error]
#[proc_macro_derive(Serialize, attributes(sro_packet))]
pub fn derive_serialize(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input);
    let args = PacketArgs::from_derive_input(&input).expect("i failed");
    let DeriveInput { ident, data, .. } = input;

    let output = serialize(&ident, &data, args);

    let output = quote! {
        impl Serialize for #ident {
            fn serialize_to(&self, mut buf: &mut bytes::BytesMut) {
                #output
            }
        }

        impl From<#ident> for bytes::Bytes {
            fn from(packet: #ident) -> bytes::Bytes {
                let mut buffer = bytes::BytesMut::with_capacity(packet.byte_size());
                packet.serialize_to(&mut buffer);
                buffer.freeze()
            }
        }
    };
    output.into()
}

#[proc_macro_error]
#[proc_macro_derive(Deserialize, attributes(silkroad))]
pub fn derive_deserialize(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input);
    let args = PacketArgs::from_derive_input(&input).expect("i failed");
    let DeriveInput { ident, data, .. } = input;
    let output = deserialize(&ident, &data, args);
    let output = quote! {
        impl Deserialize for #ident {
            fn read_from<T: std::io::Read + byteorder::ReadBytesExt>(mut reader: &mut T) -> Result<Self, SerializationError> {
                #output
            }
        }

        impl TryFrom<bytes::Bytes> for #ident {
            type Error = SerializationError;

            fn try_from(data: bytes::Bytes) -> Result<Self, Self::Error> {
                use bytes::Buf;
                let mut data_reader = data.reader();
                #ident::read_from(&mut data_reader)
            }
        }
    };
    output.into()
}

#[proc_macro_error]
#[proc_macro_derive(ByteSize, attributes(sro_packet))]
pub fn derive_size(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input);
    let args = PacketArgs::from_derive_input(&input).expect("i failed");
    let DeriveInput { ident, data, .. } = input;
    let output = size(&ident, &data, args);
    let output = quote! {
        impl ByteSize for #ident {
            fn byte_size(&self) -> usize {
                #output
            }
        }
    };
    output.into()
}

#[derive(Debug)]
pub(crate) enum UsedType<'a> {
    Primitive,
    String,
    Array(&'a Expr),
    Collection(&'a Type),
    Option(&'a Type),
    Tuple(Vec<&'a Type>),
}

pub(crate) fn get_type_of(ty: &Type) -> UsedType<'_> {
    match ty {
        Type::Array(arr) => UsedType::Array(&arr.len),
        Type::Reference(_) => abort!(ty, "References are not supported for (de)serialization."),
        Type::Tuple(tuple) => UsedType::Tuple(tuple.elems.iter().collect()),
        Type::Path(path) => {
            let full_name = path
                .path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect::<Vec<String>>()
                .join("::");

            if full_name == "String"
                || full_name == "string::String"
                || full_name == "std::string::String"
            {
                return UsedType::String;
            } else if full_name == "Vec" {
                match path.path.segments.last().expect("i failed").arguments {
                    PathArguments::None => {
                        abort!(ty, "Missing generic parameters for collection type.")
                    }
                    PathArguments::Parenthesized(_) => {
                        abort!(ty, "Cannot use parenthesized types.")
                    }
                    PathArguments::AngleBracketed(ref args) => {
                        let ty = args
                            .args
                            .iter()
                            .find_map(|arg| match arg {
                                GenericArgument::Type(ty) => Some(ty),
                                _ => None,
                            })
                            .expect("i failed");
                        return UsedType::Collection(ty);
                    }
                }
            } else if full_name == "Option" {
                match path.path.segments.last().expect("i failed").arguments {
                    PathArguments::None => {
                        abort!(ty, "Missing generic parameters for option type.")
                    }
                    PathArguments::Parenthesized(_) => {
                        abort!(ty, "Cannot use parenthesized types.")
                    }
                    PathArguments::AngleBracketed(ref args) => {
                        let ty = args
                            .args
                            .iter()
                            .find_map(|arg| match arg {
                                GenericArgument::Type(ty) => Some(ty),
                                _ => None,
                            })
                            .expect("i failed");
                        return UsedType::Option(ty);
                    }
                }
            }

            UsedType::Primitive
        }
        _ => abort!(ty, "Encountered unknown syn type."),
    }
}

/// Whether `variant` is the enum's `#[sro_packet(other)]` variant.
pub(crate) fn is_other(variant: &Variant) -> bool {
    PacketFieldArgs::from_attributes(&variant.attrs)
        .expect("i failed")
        .other
}

/// The type of the count ahead of a list: one byte, or two or four with
/// `#[sro_packet(size = 2)]` or `4`.
fn count_type(field: &Field, args: &PacketFieldArgs) -> proc_macro2::TokenStream {
    match args.size.unwrap_or(1) {
        1 => quote!(u8),
        2 => quote!(u16),
        4 => quote!(u32),
        _ => abort!(field, "the count of a list takes one byte, two or four"),
    }
}

fn get_variant_value<T: Spanned + ToTokens>(source: &T, value: usize, size: usize) -> Expr {
    let ty = match size {
        1 => "u8",
        2 => "u16",
        4 => "u32",
        8 => "u64",
        _ => abort!(source, "Unknown size"),
    };
    syn::parse_str(&format!("{}{}", value, ty)).expect("i failed")
}
