use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};
use syn::{
    Data, DeriveInput, Expr, ExprLit, Fields, Ident, Lit, LitStr, Meta, Type, parse_macro_input,
};

// Produces `TYPE`, `DATA` and `REQUIRED` consts. `DATA` is a JSON fragment
// describing the layout: an array of fields for structs, an object keyed by
// variant name for enums. Everything is built at compile time with const_format.

#[proc_macro_derive(DataLayoutConfig, attributes(config, serde))]
pub fn layout_config(input: TokenStream) -> TokenStream {
    let ast = parse_macro_input!(input as DeriveInput);
    match layout_config_impl(&ast) {
        Ok(ts) => ts.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

fn layout_config_impl(ast: &DeriveInput) -> syn::Result<TokenStream2> {
    let name = &ast.ident;
    let (impl_generics, ty_generics, where_clause) = ast.generics.split_for_impl();

    let (ty_field, data) = match &ast.data {
        Data::Struct(s) => ("subsection", layout_config_struct(name, s)?),
        Data::Enum(e) => ("enum", layout_config_enum(name, e)?),
        Data::Union(_) => {
            return Err(syn::Error::new_spanned(
                name,
                "DataLayoutConfig only supports structs and enums",
            ));
        }
    };

    Ok(quote! {
        impl #impl_generics ::nodule_portal::filegen::DataLayoutConfig for #name #ty_generics #where_clause {
            const TYPE: &'static str = #ty_field;
            const DATA: &'static str = #data;
            const REQUIRED: bool = true;
        }
    })
}

/// Builds a `concatcp!` call that joins `parts` with JSON commas.
fn join_json(open: &str, close: &str, parts: Vec<TokenStream2>) -> TokenStream2 {
    let mut joined = Vec::new();
    for (i, part) in parts.into_iter().enumerate() {
        if i > 0 {
            joined.push(quote! { "," });
        }
        joined.push(part);
    }
    quote! {
        ::nodule_portal::const_format::concatcp!(#open, #(#joined,)* #close)
    }
}

fn layout_config_struct(ident: &Ident, data: &syn::DataStruct) -> syn::Result<TokenStream2> {
    let fields = match &data.fields {
        Fields::Named(named) => &named.named,
        _ => {
            return Err(syn::Error::new_spanned(
                ident,
                "DataLayoutConfig requires named fields",
            ));
        }
    };

    let parts = fields
        .iter()
        .map(|field| {
            let field_name = field.ident.as_ref().unwrap().to_string();
            let field_ty = &field.ty;
            quote! {
                ::nodule_portal::const_format::formatcp!(
                    "{{\"id\": \"{}\", \"label\": \"{}\", \"type\": \"{}\", \"data\": {}, \"restrictions\": {{{}}}, \"required\": {}}}",
                    #field_name,
                    #field_name,
                    <#field_ty>::TYPE,
                    <#field_ty>::DATA,
                    <#field_ty>::RESTRICTION,
                    <#field_ty>::REQUIRED
                )
            }
        })
        .collect();

    Ok(join_json("[", "]", parts))
}

fn layout_config_enum(ident: &Ident, data: &syn::DataEnum) -> syn::Result<TokenStream2> {
    if data.variants.is_empty() {
        return Err(syn::Error::new_spanned(
            ident,
            "DataLayoutConfig requires at least one enum variant",
        ));
    }

    let mut parts = Vec::new();
    for variant in &data.variants {
        let variant_name = variant.ident.to_string();
        match &variant.fields {
            Fields::Unit => parts.push(quote! {
                ::nodule_portal::const_format::formatcp!("\"{}\": []", #variant_name)
            }),
            Fields::Unnamed(fs) if fs.unnamed.len() == 1 => {
                let ty = &fs.unnamed.first().unwrap().ty;
                parts.push(quote! {
                    ::nodule_portal::const_format::formatcp!("\"{}\": {}", #variant_name, <#ty>::DATA)
                });
            }
            _ => {
                return Err(syn::Error::new_spanned(
                    &variant.ident,
                    "only unit variants and single-field tuple variants are supported",
                ));
            }
        }
    }

    Ok(join_json("{", "}", parts))
}

// Implements `filegen::ConfigsRoot<S>` for a struct whose named fields are
// each a config section. For every section `s` of type `T` it registers:
//
//   * `GET  /config/s`  -> `LoadConfig<T>`    (serializes `T::load_config`)
//   * `POST /update/s`  -> `ConfigChange<T>`  (parses + `T::on_new_config`)
//
// and generates a `file_table()` with one HTML page per section plus a
// compile-time `/layout` JSON describing every section. The default page path
// is `<field>.html`; override it on a field with `#[page = "/..."]` (or the
// more explicit `#[configs_root(page = "/...")]`). A leading `/` is optional
// and is stripped for the file-table key (`"/"` becomes the empty key, i.e.
// the site root).

#[proc_macro_derive(ConfigsRoot, attributes(configs_root, page))]
pub fn configs_root(input: TokenStream) -> TokenStream {
    let ast = parse_macro_input!(input as DeriveInput);
    match configs_root_impl(&ast) {
        Ok(ts) => ts.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

fn configs_root_impl(ast: &DeriveInput) -> syn::Result<TokenStream2> {
    let name = &ast.ident;

    let fields = match &ast.data {
        Data::Struct(s) => match &s.fields {
            Fields::Named(nf) => &nf.named,
            _ => {
                return Err(syn::Error::new_spanned(
                    name,
                    "ConfigsRoot requires a struct with named fields",
                ));
            }
        },
        _ => {
            return Err(syn::Error::new_spanned(
                name,
                "ConfigsRoot only supports structs",
            ));
        }
    };

    // Optional pinned app-state type: `#[configs_root(state = AppState)]`.
    // Without it the generated impl is generic over the state type, so every
    // section must implement `PageHandle<S>` for all `S`.
    let mut concrete_state: Option<Type> = None;
    let mut concrete_authmanager: Option<Type> = None;
    for attr in &ast.attrs {
        if !attr.path().is_ident("configs_root") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("state") {
                concrete_state = Some(meta.value()?.parse()?);
                Ok(())
            } else if meta.path.is_ident("auth") {
                concrete_authmanager = Some(meta.value()?.parse()?);
                Ok(())
            } else {
                Err(meta.error(
                    "unsupported configs_root option; expected `state = <Type>` or `auth = <Type>`",
                ))
            }
        })?;
    }

    let auth_ty = match concrete_authmanager {
        Some(ty) => quote!(#ty),
        None => quote!(::nodule_portal::auth::NoAuth),
    };

    // The state generic is introduced on the impl only; `__State` is unlikely
    // to collide with anything the user wrote in the struct definition.
    let state_ty: TokenStream2 = match &concrete_state {
        Some(ty) => quote!(#ty),
        None => quote!(__State),
    };

    let mut impl_params: Vec<TokenStream2> = Vec::new();
    if concrete_state.is_none() {
        impl_params.push(quote!(__State));
    }
    for p in &ast.generics.params {
        impl_params.push(quote!(#p));
    }
    let impl_generics = if impl_params.is_empty() {
        quote!()
    } else {
        quote!(<#(#impl_params),*>)
    };
    let (_, ty_generics, ast_where) = ast.generics.split_for_impl();

    // Bound every section type on `PageHandle` so the generated handlers are
    // valid `Handler<State>` implementations (this is what threads state into
    // each section without putting it on the struct).
    let mut bounds: Vec<TokenStream2> = Vec::new();
    if let Some(wc) = ast_where {
        for pred in &wc.predicates {
            bounds.push(quote!(#pred));
        }
    }
    for field in fields {
        let ty = &field.ty;
        bounds.push(quote!(#ty: ::nodule_portal::filegen::PageHandle<#state_ty>));
    }
    let where_clause = if bounds.is_empty() {
        quote!()
    } else {
        quote!(where #(#bounds),*)
    };

    // Build the route list type and its value in lockstep. Each section
    // contributes a GET (load) route followed by a POST (save) route.
    let mut route_ty = quote! { ::nodule_portal::webserver::router::NoRoute };
    let mut route_val = quote! {
        ::nodule_portal::webserver::router::ApiRouterBuilder::new().with_state(state)
    };

    route_ty = quote! {
        ::nodule_portal::webserver::router::Route<
            ::nodule_portal::auth::AuthWrapper<#state_ty, #auth_ty, ::nodule_portal::filegen::ValidAPI>,
            ::nodule_portal::webserver::router::Route<
                ::nodule_portal::auth::PasswordAuthHandler<#state_ty, #auth_ty>,
                #route_ty
            >
        >
    };

    // Create the authentication apis
    route_val = quote! {
        #route_val
        .route(
            ::nodule_portal::webserver::Method::Post,
            "/api/login",
            ::nodule_portal::auth::PasswordAuthHandler::<#state_ty, #auth_ty>::new(),
        )
        // Here 403 defines expired. If the response is 200 then it is valid
        .route(
            ::nodule_portal::webserver::Method::Get,
            "/api/validate_token",
            ::nodule_portal::auth::AuthWrapper::<#state_ty, #auth_ty, ::nodule_portal::filegen::ValidAPI>::new(::nodule_portal::filegen::ValidAPI {}),
        )
    };

    // Compile-time layout: one subsection node per section. The layout also
    // carries the page URL so the shared JS can build the section navigation.
    let mut layout_parts: Vec<TokenStream2> = Vec::new();
    let mut page_consts: Vec<TokenStream2> = Vec::new();

    // Static assets shared by every section page. The root key is deliberately
    // absent: `/` is a 404 unless a section explicitly claims it with
    // `#[page = "/"]`.
    let mut table_entries: Vec<(String, TokenStream2)> = vec![
        ("app.js".into(), quote!(::nodule_portal::APP_JS)),
        ("icon.svg".into(), quote!(::nodule_portal::ICON_SVG)),
        ("layout".into(), quote!(LAYOUT)),
        (
            "login.html".into(),
            quote!(::nodule_portal::LOGIN_HTML),
        ),
        ("login.js".into(), quote!(::nodule_portal::LOGIN_JS)),
        (
            "styles.css".into(),
            quote!(::nodule_portal::STYLES_CSS),
        ),
    ];
    let mut seen_keys: Vec<String> = table_entries.iter().map(|(key, _)| key.clone()).collect();

    for (index, field) in fields.iter().enumerate() {
        let ident = field
            .ident
            .as_ref()
            .expect("named fields always have an ident");
        let id = ident.to_string();
        let ty = &field.ty;
        let config_path = format!("/api/config/{id}");
        let update_path = format!("/api/update/{id}");

        route_ty = quote! {
            ::nodule_portal::webserver::router::Route<
                ::nodule_portal::auth::AuthWrapper::<#state_ty, #auth_ty, ::nodule_portal::filegen::ConfigChange<#ty>>,
                ::nodule_portal::webserver::router::Route<
                    ::nodule_portal::auth::AuthWrapper::<#state_ty, #auth_ty, ::nodule_portal::filegen::LoadConfig<#ty>>,
                    #route_ty
                >
            >
        };
        route_val = quote! {
            #route_val
                .route(
                    ::nodule_portal::webserver::Method::Get,
                    #config_path,
                    ::nodule_portal::auth::AuthWrapper::<_, #auth_ty, _>::new(::nodule_portal::filegen::LoadConfig::<#ty>::new()),
                )
                .route(
                    ::nodule_portal::webserver::Method::Post,
                    #update_path,
                    ::nodule_portal::auth::AuthWrapper::<_, #auth_ty, _>::new(::nodule_portal::filegen::ConfigChange::<#ty>::new()),
                )
        };

        // A page path may be supplied as `#[page = "..."]` or as the more
        // explicit `#[configs_root(page = "...")]`.
        let raw_path = section_page(field)?.unwrap_or_else(|| format!("{id}.html"));
        let file_key = normalize_file_key(&raw_path);
        if seen_keys.iter().any(|key| key == &file_key) {
            return Err(syn::Error::new_spanned(
                ident,
                format!("duplicate config page path `{file_key}`"),
            ));
        }
        seen_keys.push(file_key.clone());

        let page_ident = format_ident!("__CONFIG_PAGE_{index}");
        page_consts.push(quote! {
            const #page_ident: &[u8] = ::nodule_portal::const_format::str_replace!(
                ::nodule_portal::INDEX_HTML_STR,
                "__CONFIG_SECTION__",
                #id,
            )
            .as_bytes();
        });
        table_entries.push((file_key.clone(), quote!(#page_ident)));

        let page_url = if file_key.is_empty() {
            "/".to_string()
        } else {
            format!("/{file_key}")
        };
        let page_url = json_escape(&page_url);

        layout_parts.push(quote! {
            ::nodule_portal::const_format::formatcp!(
                "{{\"id\":\"{}\",\"label\":\"{}\",\"type\":\"subsection\",\"path\":\"{}\",\"data\":{},\"restrictions\":{{{}}},\"required\":true}}",
                #id,
                #id,
                #page_url,
                <#ty as ::nodule_portal::filegen::DataLayoutConfig>::DATA,
                <#ty as ::nodule_portal::filegen::DataLayoutConfig>::RESTRICTION
            )
        });

        // Create a redirect for root directory
        if index == 0 {
            route_ty = quote! {
                ::nodule_portal::webserver::router::Route<
                    ::nodule_portal::filegen::RootRedirect<#state_ty, #auth_ty>,
                    #route_ty
                >
            };
            route_val = quote! {
                #route_val
                    .route(
                        ::nodule_portal::webserver::Method::Get,
                        "/",
                        ::nodule_portal::filegen::RootRedirect::new(#file_key),
                    )
            };
        }
    }

    let layout = join_json("[", "]", layout_parts);

    // `FileTable` uses binary search, so the keys must be sorted ascending.
    table_entries.sort_by(|a, b| a.0.cmp(&b.0));
    let table = table_entries.iter().map(|(key, value)| {
        let key = LitStr::new(key, proc_macro2::Span::call_site());
        quote!((#key, #value))
    });

    Ok(quote! {
        impl #impl_generics ::nodule_portal::filegen::ConfigsRoot<#state_ty> for #name #ty_generics #where_clause {
            type Routes = #route_ty;

            fn file_table() -> ::nodule_portal::webserver::filemanager::FileTable {
                static LAYOUT: &[u8] = #layout.as_bytes();
                #(#page_consts)*
                static TABLE: &[(&str, &[u8])] = &[#(#table),*];
                ::nodule_portal::webserver::filemanager::FileTable::new(TABLE)
            }

            fn router(state: #state_ty) -> ::nodule_portal::webserver::router::ApiRouterBuilder<#state_ty, Self::Routes> {
                #route_val
            }
        }
    })
}

/// Reads a page-path override from a section field. Supports both
/// `#[page = "..."]` and `#[configs_root(page = "...")]`.
fn section_page(field: &syn::Field) -> syn::Result<Option<String>> {
    let mut page = None;
    for attr in &field.attrs {
        if attr.path().is_ident("page") {
            match &attr.meta {
                Meta::NameValue(nv) => match &nv.value {
                    Expr::Lit(ExprLit {
                        lit: Lit::Str(value),
                        ..
                    }) => {
                        page = Some(value.value());
                    }
                    _ => {
                        return Err(syn::Error::new_spanned(
                            &nv.value,
                            "page must be a string literal",
                        ));
                    }
                },
                _ => {
                    return Err(syn::Error::new_spanned(
                        attr,
                        "page must be a string literal",
                    ));
                }
            }
        } else if attr.path().is_ident("configs_root") {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("page") {
                    let value: LitStr = meta.value()?.parse()?;
                    page = Some(value.value());
                    Ok(())
                } else {
                    Err(meta.error("unsupported configs_root option; expected `page = \"...\"`"))
                }
            })?;
        }
    }
    Ok(page)
}

/// File-table keys are request paths without the leading slash. `/` is the
/// empty key, matching how the webserver strips the prefix before lookup.
fn normalize_file_key(path: &str) -> String {
    path.trim_start_matches('/').to_string()
}

fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}
