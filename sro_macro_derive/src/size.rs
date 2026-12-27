use darling::FromAttributes;
use proc_macro2::{Ident, TokenStream};
use proc_macro_error::abort;
use quote::{format_ident, quote, quote_spanned};
use syn::{spanned::Spanned, Data, Field, Fields, Index, Type};

use crate::{
    count_type, get_type_of, is_other, PacketArgs, PacketFieldArgs, UsedType, DEFAULT_LIST_TYPE,
};

pub(crate) fn size(ident: &Ident, data: &Data, args: PacketArgs) -> TokenStream {
    match *data {
        Data::Struct(ref struct_data) => match &struct_data.fields {
            Fields::Named(named) => {
                let content = named.named.iter().map(|field| {
                    let ident = field.ident.as_ref().expect("i failed");
                    generate_size_for(field, quote!(self.#ident))
                });
                quote_spanned! { ident.span() =>
                    #(#content)+*
                }
            }
            Fields::Unnamed(unnamed) => {
                let content = unnamed.unnamed.iter().enumerate().map(|(i, field)| {
                    let ident = Index::from(i);
                    generate_size_for(field, quote!(self.#ident))
                });
                quote_spanned! { ident.span() =>
                    #(#content)+*
                }
            }
            Fields::Unit => {
                quote!(0)
            }
        },
        Data::Enum(ref enum_data) => {
            let arms = enum_data.variants.iter().map(|variant| {
                let name = &variant.ident;
                // The `other` variant's first field is the value, which the
                // `#size` below already counts, so it is matched as `_`.
                let skip = usize::from(is_other(variant));
                match &variant.fields {
                    Fields::Named(named) => {
                        let idents = named
                            .named
                            .iter()
                            .map(|field| field.ident.as_ref().expect("i failed"))
                            .collect::<Vec<&Ident>>();
                        let (skipped, counted) = idents.split_at(skip);
                        let content = named
                            .named
                            .iter()
                            .zip(&idents)
                            .skip(skip)
                            .map(|(field, ident)| generate_size_for(field, quote!(#ident)));
                        let sum = sum_of(content);

                        quote_spanned! { name.span() =>
                            #ident::#name { #(#skipped: _,)* #(#counted),* } => {
                                #sum
                            }
                        }
                    }
                    Fields::Unnamed(unnamed) => {
                        let idents = (0..unnamed.unnamed.len())
                            .map(|i| format_ident!("t{}", i))
                            .collect::<Vec<Ident>>();
                        let (skipped, counted) = idents.split_at(skip);
                        let skipped = skipped.iter().map(|_| quote!(_));
                        let content = unnamed
                            .unnamed
                            .iter()
                            .zip(&idents)
                            .skip(skip)
                            .map(|(field, ident)| generate_size_for(field, quote!(#ident)));
                        let sum = sum_of(content);

                        quote_spanned! { name.span() =>
                            #ident::#name(#(#skipped,)* #(#counted),*) => {
                                #sum
                            }
                        }
                    }
                    Fields::Unit => {
                        quote_spanned! { name.span() =>
                            #ident::#name => 0
                        }
                    }
                }
            });
            let size = args.size.unwrap_or(1);
            quote_spanned! { ident.span() =>
                #size + match &self {
                    #(#arms),*
                }
            }
        }
        Data::Union(_) => {
            quote!(0)
        }
    }
}

/// `a + b + …` over a variant's counted fields; `0` when there are none (an
/// `other` variant that carries only its value).
fn sum_of(content: impl Iterator<Item = TokenStream>) -> TokenStream {
    let content = content.collect::<Vec<_>>();
    if content.is_empty() {
        quote!(0)
    } else {
        quote!(#(#content)+*)
    }
}

fn generate_size_for(field: &Field, ident: TokenStream) -> TokenStream {
    let ty = get_type_of(&field.ty);
    let field_args = PacketFieldArgs::from_attributes(&field.attrs).expect("i failed");
    match ty {
        UsedType::Primitive => {
            quote_spanned!(field.span() => #ident.byte_size())
        }
        UsedType::String => {
            // Mirror the serialize derive: UTF-16 strings occupy 2 bytes per
            // code unit, so byte-length math must use `encode_utf16().count()`.
            match field_args.size.unwrap_or(1) {
                2 => quote_spanned! { field.span() =>
                    2 + #ident.encode_utf16().count() * 2
                },
                size => quote_spanned! { field.span() =>
                    2 + #ident.len() * #size
                },
            }
        }
        UsedType::Array(_) => {
            quote_spanned!(field.span() => #ident.len())
        }
        UsedType::Collection(inner) => {
            let inner_ty = get_type_of(inner);
            let inner_ts = generate_size_for_inner(inner, &inner_ty, quote!(elem));
            let length_type = field_args.list_type.as_deref().unwrap_or(DEFAULT_LIST_TYPE);
            if length_type == "by-size-field" {
                // The count lives in a separate field that is sized on its own,
                // and the list carries neither a terminator nor per-element
                // markers — so the elements are the whole contribution. Lumping
                // this in with `break`/`has-more` below over-counted it by
                // `1 + len`, which `byte_size()` reported but nothing else read.
                quote_spanned! { field.span() =>
                    #ident.iter().map(|elem| #inner_ts).sum::<usize>()
                }
            } else if length_type == "break" || length_type == "has-more" {
                quote_spanned! { field.span() =>
                    1 + #ident.iter().map(|elem| #inner_ts + 1).sum::<usize>()
                }
            } else {
                let count = count_type(field, &field_args);
                quote_spanned! { field.span() =>
                    size_of::<#count>() + #ident.iter().map(|elem| #inner_ts).sum::<usize>()
                }
            }
        }
        UsedType::Option(inner) => {
            let inner_ty = get_type_of(inner);
            let inner_ts = generate_size_for_inner(inner, &inner_ty, quote!(elem));
            // `when`-conditional options have no presence flag (see the
            // serialize derive), so their size is exactly the inner value's
            // size when present. Plain options add the flag byte.
            if field_args.when.is_some() {
                quote_spanned! { field.span() =>
                    #ident.as_ref().map(|elem| #inner_ts).unwrap_or(0)
                }
            } else {
                let size = 1usize;
                quote_spanned! { field.span() =>
                    #size + #ident.as_ref().map(|elem| #inner_ts).unwrap_or(0)
                }
            }
        }
        UsedType::Tuple(inner) => {
            let content = (0..inner.len()).map(Index::from).map(|index| {
                quote_spanned! { field.span() =>
                    #ident.#index.byte_size()
                }
            });
            quote_spanned! { field.span() =>
                #(#content)+*
            }
        }
    }
}

fn generate_size_for_inner(ty: &Type, used_type: &UsedType, ident: TokenStream) -> TokenStream {
    match used_type {
        UsedType::Primitive => {
            quote!(#ident.byte_size())
        }
        UsedType::String => {
            quote!(2 + #ident.len())
        }
        UsedType::Array(_) => {
            quote!(#ident.len())
        }
        UsedType::Collection(_) => {
            abort!(ty, "Cannot nest vectors. Create a wrapper struct instead.");
        }
        UsedType::Option(_) => {
            abort!(ty, "Cannot nest options. Create a wrapper struct instead.")
        }
        UsedType::Tuple(inner) => {
            let content = (0..inner.len())
                .map(Index::from)
                .map(|index| quote!(#ident.#index.byte_size()));
            quote!(#(#content)+*)
        }
    }
}
