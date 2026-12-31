//! The derive macro of dejavu's `Config` trait. Use it from `dejavu`, which
//! exports it together with the trait.

use proc_macro::TokenStream;
use quote::{quote, quote_spanned};
use syn::ext::IdentExt as _;
use syn::spanned::Spanned as _;
use syn::{Data, DeriveInput, Error, Fields, Result, parse_macro_input};

/// Make a struct a config that jobs can take.
///
/// It lets a field be set by its name, such as `-e MotdConfig.owner=Ana` on
/// the command line. The struct also needs `Debug` and `Default`, and every
/// field's type `FromArg` and `Clone`.
#[proc_macro_derive(Config)]
pub fn derive_config(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand(&input).unwrap_or_else(|error| error.to_compile_error()).into()
}

fn expand(input: &DeriveInput) -> Result<proc_macro2::TokenStream> {
    let config = &input.ident;
    let Data::Struct(data) = &input.data else {
        return Err(Error::new(config.span(), "a config is a struct with named fields"));
    };
    let fields = match &data.fields {
        Fields::Named(fields) => &fields.named,
        Fields::Unnamed(_) | Fields::Unit => {
            return Err(Error::new(config.span(), "a config is a struct with named fields"));
        }
    };
    if !input.generics.params.is_empty() {
        return Err(Error::new(input.generics.span(), "a config cannot be generic"));
    }

    let mut names = Vec::new();
    let mut setters = Vec::new();
    for field in fields {
        let Some(ident) = &field.ident else { continue };
        // Without the `r#` of a field such as `r#type`.
        let name = ident.unraw().to_string();
        let ty = &field.ty;
        // At the type, so an error that it has no `FromArg` points there.
        let parse = quote_spanned!(ty.span()=> <#ty as ::dejavu::FromArg>::from_arg(value)?);
        setters.push(quote! {
            if field.eq_ignore_ascii_case(#name) {
                let parsed = #parse;
                return ::core::result::Result::Ok(::std::boxed::Box::new(move |config: &mut Self| {
                    config.#ident = ::core::clone::Clone::clone(&parsed);
                }));
            }
        });
        names.push(name);
    }
    let config_name = config.to_string();
    Ok(quote! {
        #[automatically_derived]
        impl ::dejavu::Config for #config {
            fn parse_override(
                field: &str,
                value: &str,
            ) -> ::dejavu::__private::Result<::dejavu::ConfigOverride<Self>> {
                #(#setters)*
                ::core::result::Result::Err(::dejavu::__private::no_field(#config_name, field, value, &[#(#names),*]))
            }
        }
    })
}
