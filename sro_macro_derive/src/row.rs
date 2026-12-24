//! `#[derive(Row)]` for `sro_textdata::Row`: the fields read the columns of a
//! table line in the order they are declared, so a row type is the one place
//! its columns are named. The struct names its files and its width
//! (`#[row(files = [..], columns = n, service)]`, and `section = ".."` for a
//! table in one `#section` of its file, `block_comments` where its file has
//! `/* .. */` comments); a field may skip unread
//! columns before it (`skip = n`), read through a function (`with = path`,
//! `fn(&str) -> Option<T>`) or be the table's key (`key`, a type `Into<u32>`).
//! An array field reads as many columns as it is long. Reading more columns
//! than the table has is a compile error.

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Expr, ExprLit, Fields, Lit, LitInt, LitStr, Path, Token, Type};

pub(crate) fn derive(input: DeriveInput) -> syn::Result<TokenStream> {
    let mut files = Vec::new();
    let mut columns: Option<LitInt> = None;
    let mut service = false;
    let mut section: Option<LitStr> = None;
    let mut block_comments = false;
    for attr in input.attrs.iter().filter(|a| a.path().is_ident("row")) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("files") {
                let (list, value);
                value = meta.value()?;
                syn::bracketed!(list in value);
                files.extend(Punctuated::<LitStr, Token![,]>::parse_terminated(&list)?);
            } else if meta.path.is_ident("columns") {
                columns = Some(meta.value()?.parse()?);
            } else if meta.path.is_ident("service") {
                service = true;
            } else if meta.path.is_ident("section") {
                section = Some(meta.value()?.parse()?);
            } else if meta.path.is_ident("block_comments") {
                block_comments = true;
            } else {
                return Err(meta.error(
                    "expected `files`, `columns`, `service`, `section` or `block_comments`",
                ));
            }
            Ok(())
        })?;
    }
    let ident = &input.ident;
    if files.is_empty() {
        let message = "a row names its files: #[row(files = [\"..\"])]";
        return Err(syn::Error::new_spanned(ident, message));
    }
    let Some(columns) = columns else {
        let message = "a row names its width: #[row(columns = n)]";
        return Err(syn::Error::new_spanned(ident, message));
    };
    let width: usize = columns.base10_parse()?;
    let named = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(named) => &named.named,
            _ => return Err(syn::Error::new_spanned(ident, "a row has named fields")),
        },
        _ => return Err(syn::Error::new_spanned(ident, "a row is a struct")),
    };

    let mut reads = Vec::new();
    let mut names = Vec::new();
    let mut key = None;
    let mut used = usize::from(service);
    for field in named {
        let mut skip = 0usize;
        let mut with: Option<Path> = None;
        let mut is_key = false;
        for attr in field.attrs.iter().filter(|a| a.path().is_ident("row")) {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("skip") {
                    skip = meta.value()?.parse::<LitInt>()?.base10_parse()?;
                } else if meta.path.is_ident("with") {
                    with = Some(meta.value()?.parse()?);
                } else if meta.path.is_ident("key") {
                    is_key = true;
                } else {
                    return Err(meta.error("expected `skip`, `with` or `key`"));
                }
                Ok(())
            })?;
        }
        let name = field.ident.as_ref().expect("named field");
        let ty = &field.ty;
        if skip > 0 {
            reads.push(quote! { __fields.skip(#skip); });
            used += skip;
        }
        let value = match (&with, ty) {
            (Some(with), _) => {
                used += 1;
                quote! { __fields.read_by(#with)? }
            }
            (None, Type::Array(array)) => {
                let len = array_len(&array.len)?;
                used += len;
                let each = (0..len).map(|_| quote_spanned! {array.elem.span()=> __fields.read()? });
                quote! { [#(#each),*] }
            }
            (None, _) => {
                used += 1;
                quote_spanned! {ty.span()=> __fields.read()? }
            }
        };
        reads.push(quote! { let #name: #ty = #value; });
        names.push(name);
        if is_key {
            if key.is_some() {
                return Err(syn::Error::new_spanned(name, "a row has one key"));
            }
            key = Some(name);
        }
    }
    if used > width {
        let message = format!("the fields read {used} columns, but the table has {width}");
        return Err(syn::Error::new_spanned(&columns, message));
    }

    let key = key.map(|name| {
        quote! {
            fn key(&self) -> ::core::option::Option<u32> {
                ::core::option::Option::Some(::core::convert::Into::<u32>::into(self.#name))
            }
        }
    });
    let section = match section {
        Some(name) => quote! { ::core::option::Option::Some(#name) },
        None => quote! { ::core::option::Option::None },
    };
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    Ok(quote! {
        impl #impl_generics ::sro_textdata::Row for #ident #ty_generics #where_clause {
            const FILES: &'static [&'static str] = &[#(#files),*];
            const COLUMNS: usize = #width;
            const SERVICE: bool = #service;
            const SECTION: ::core::option::Option<&'static str> = #section;
            const BLOCK_COMMENTS: bool = #block_comments;

            fn parse(
                __fields: &mut ::sro_textdata::Fields<'_>,
            ) -> ::core::result::Result<Self, ::sro_textdata::RowError> {
                #(#reads)*
                ::core::result::Result::Ok(Self { #(#names),* })
            }

            #key
        }
    })
}

fn array_len(len: &Expr) -> syn::Result<usize> {
    match len {
        Expr::Lit(ExprLit {
            lit: Lit::Int(len), ..
        }) => len.base10_parse(),
        _ => Err(syn::Error::new_spanned(
            len,
            "an array field of a row has a literal length",
        )),
    }
}
