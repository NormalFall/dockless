use proc_macro::TokenStream;
use std::{collections::BTreeMap, env, path::PathBuf, str::FromStr};
use syn::{
    parse::{Parse, ParseStream},
    parse_macro_input, LitBool, LitStr, Token,
};
use walkdir::WalkDir;

struct MacroArgs {
    path: LitStr,
    implicit_index: bool,
}

impl Parse for MacroArgs {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let path: LitStr = input.parse()?;
        let mut implicit_index = false;

        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
            if !input.is_empty() {
                let name: syn::Ident = input.parse()?;
                if name != "index_fallback" {
                    return Err(syn::Error::new(name.span(), "expected `index_fallback`"));
                }
                input.parse::<Token![=]>()?;
                implicit_index = input.parse::<LitBool>()?.value;
            }
        }

        Ok(MacroArgs { path, implicit_index })
    }
}

/// # Inputs
///
/// * `path` (required): a string literal naming the assets directory, relative
///   to `CARGO_MANIFEST_DIR`. Every file under it is embedded, keyed by its
///   path relative to that directory with `/` separators (for example
///   `css/site.css`).
///
/// * `implicit_index` (optional, default `false`): a boolean literal. When
///   `true`, each `index.html` also gets a key for its containing directory,
///   with a trailing slash (`docs/index.html` is also reachable as `docs/`).
///   An existing key is never overwritten.
/// 
/// # Example
///
/// ```rust,ignore
/// const ASSETS: FileTable = mk_webserver_table!("assets", implicit_index = true);
/// ```
#[proc_macro]
pub fn mk_webserver_table(input: TokenStream) -> TokenStream {
    let args = parse_macro_input!(input as MacroArgs);
    let lit = &args.path;

    let manifest_dir = env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".into());
    let root = PathBuf::from(manifest_dir).join(lit.value());

    if !root.is_dir() {
        return syn::Error::new(lit.span(), format!("assets folder not found: {}", root.display()))
            .to_compile_error()
            .into();
    }

    // Absolute path of every file, indexed by position.
    let mut files: Vec<PathBuf> = Vec::new();
    // URL-style key -> index into `files`. BTreeMap keeps keys sorted for binary search.
    let mut keys: BTreeMap<String, usize> = BTreeMap::new();

    for entry in WalkDir::new(&root) {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                return syn::Error::new(lit.span(), format!("walk error: {e}"))
                    .to_compile_error()
                    .into();
            }
        };

        if entry.file_type().is_dir() {
            continue;
        }

        let path = entry.path().to_path_buf();
        let rel = path.strip_prefix(&root).unwrap_or(path.as_path());
        let key = rel.to_string_lossy().replace('\\', "/");

        let idx = files.len();
        files.push(path);
        keys.insert(key.clone(), idx);

        if args.implicit_index && (key == "index.html" || key.ends_with("/index.html")) {
            let dir_key = key[..key.len() - "index.html".len()].to_string();
            keys.entry(dir_key).or_insert(idx);
        }
    }

    let mut code = String::from("{\n");

    // One include_bytes! per file. Cargo tracks these, so editing an asset triggers a rebuild.
    code.push_str("static FILES: &[&[u8]] = &[\n");
    for path in &files {
        code.push_str(&format!("    include_bytes!({:?}),\n", path.to_string_lossy()));
    }
    code.push_str("];\n");

    // Sorted (key, bytes) table. Each entry points into FILES, so fallback keys don't duplicate data.
    code.push_str("static TABLE: &[(&str, &[u8])] = &[\n");
    for (key, idx) in &keys {
        code.push_str(&format!("    ({:?}, FILES[{}]),\n", key, idx));
    }
    code.push_str("];\n");

    code.push_str("::dockless::filemanager::FileTable::new(TABLE)\n}");

    TokenStream::from_str(&code).unwrap()
}