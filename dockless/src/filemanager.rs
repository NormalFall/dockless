pub use dockless_macros::mk_webserver_table;

pub struct FileTable {
    table: &'static [(&'static str, &'static [u8])],
}

impl FileTable {
    pub fn new(table: &'static [(&'static str, &'static [u8])]) -> Self {
        Self { table }
    }

    pub fn get_path(&self, path: &str) -> Option<&'static [u8]> {
        self.table
            .binary_search_by_key(&path, |&(k, _)| k)
            .ok()
            .map(|i| self.table[i].1)
    }
}

pub fn get_mime<'a>(extension: Option<&'a str>) -> &'static str {
    match extension {
        // Web & Documents
        Some("html") | Some("htm") => "text/html",
        Some("css") => "text/css",
        Some("js") | Some("mjs") | Some("cjs") => "application/javascript",
        Some("json") => "application/json",
        Some("xml") => "application/xml",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") | Some("jpe") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("svg") => "image/svg+xml",
        Some("pdf") => "application/pdf",
        Some("txt") => "text/plain",
        Some("md") => "text/markdown",

        // Archives & Compressed Files
        Some("zip") => "application/zip",
        Some("gz") | Some("gzip") => "application/gzip",
        Some("tar") => "application/x-tar",
        Some("rar") => "application/vnd.rar",
        Some("7z") => "application/x-7z-compressed",

        // Executables & Scripts (Platform specific)
        Some("exe") => "application/x-msdownload", // Windows
        Some("dll") => "application/x-msdownload", // Windows
        Some("so") => "application/octet-stream",  // Linux shared object
        Some("dylib") => "application/octet-stream", // macOS dynamic library

        // Data & Spreadsheets
        Some("csv") => "text/csv",
        Some("xls") | Some("xlsx") => "application/vnd.ms-excel",
        Some("ods") => "application/vnd.oasis.opendocument.spreadsheet",

        // Code Sources (Non-JS)
        Some("py") => "text/x-python",
        Some("rb") => "text/x-ruby",
        Some("go") => "text/x-go",
        Some("rs") => "text/x-rust",
        Some("c") | Some("h") => "text/plain", // Often treated as plain text by parsers unless specific headers exist
        Some("cpp") | Some("hpp") => "text/plain",

        _ => "application/octet-stream", // Default fallback for unknown types
    }
}
