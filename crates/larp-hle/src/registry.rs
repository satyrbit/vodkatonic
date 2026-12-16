//! The table of everything we implement.

use std::sync::LazyLock;

use crate::modules;

/// One function we implement, under the name the title imports (`#n` for an
/// ordinal).
#[derive(Debug, Clone, Copy)]
pub struct HleExport {
    pub name: &'static str,
    pub address: usize,
}

/// A group of implementations and the DLL names they answer for.
#[derive(Debug)]
pub struct HleModule {
    /// Human-readable name, e.g. "kernel".
    pub name: &'static str,
    /// Lower-case DLL names served. A trailing `*` matches a prefix, which
    /// covers versioned API sets (`api-ms-win-core-libraryloader-l1-2-0.dll`).
    pub dlls: &'static [&'static str],
    pub exports: Vec<HleExport>,
}

impl HleModule {
    pub fn serves(&self, dll: &str) -> bool {
        self.dlls
            .iter()
            .any(|pattern| match pattern.strip_suffix('*') {
                Some(prefix) => dll
                    .get(..prefix.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(prefix)),
                None => dll.eq_ignore_ascii_case(pattern),
            })
    }
}

/// Declares an export whose Rust name equals the imported name.
#[macro_export]
macro_rules! hle_export {
    ($f:ident) => {
        $crate::HleExport {
            name: stringify!($f),
            address: $f as *const () as usize,
        }
    };
}

static REGISTRY: LazyLock<Vec<HleModule>> = LazyLock::new(modules::all);

/// All modules we implement.
pub fn registry() -> &'static [HleModule] {
    &REGISTRY
}

// Keep registry order for duplicate names. The DLL check remains mandatory
// even for a unique symbol, including overrides of real host modules.
type Candidate<'a> = (&'a HleModule, &'a HleExport);

fn index(modules: &[HleModule]) -> Vec<Candidate<'_>> {
    let mut entries: Vec<_> = modules
        .iter()
        .flat_map(|m| m.exports.iter().map(move |e| (m, e)))
        .collect();
    entries.sort_by_key(|(_, e)| e.name);
    entries
}

fn find(entries: &[Candidate<'_>], dll: &str, name: &str) -> Option<usize> {
    let start = entries.partition_point(|(_, e)| e.name < name);
    entries[start..]
        .iter()
        .take_while(|(_, e)| e.name == name)
        .find(|(m, _)| m.serves(dll))
        .map(|(_, e)| e.address)
}

pub(crate) fn lookup(dll: &str, name: &str) -> Option<usize> {
    static BY_NAME: LazyLock<Vec<Candidate<'static>>> = LazyLock::new(|| index(registry()));
    find(&BY_NAME, dll, name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn original_lookup(dll: &str, name: &str) -> Option<usize> {
        registry()
            .iter()
            .filter(|m| {
                let lower = dll.to_ascii_lowercase();
                m.dlls.iter().any(|&p| match p.strip_suffix('*') {
                    Some(prefix) => lower.starts_with(prefix),
                    None => lower == p,
                })
            })
            .flat_map(|m| &m.exports)
            .find(|e| e.name == name)
            .map(|e| e.address)
    }

    #[test]
    fn duplicate_names_keep_first_matching_module_and_export() {
        let module = |dlls, address| HleModule {
            name: "test",
            dlls,
            exports: vec![
                HleExport {
                    name: "Same",
                    address,
                },
                HleExport {
                    name: "Same",
                    address: 99,
                },
            ],
        };
        let modules = [module(&["api-*"], 1), module(&["api-v1", "other.dll"], 2)];
        let entries = index(&modules);
        assert_eq!(find(&entries, "API-v1", "Same"), Some(1));
        assert_eq!(find(&entries, "OTHER.DLL", "Same"), Some(2));
        assert_eq!(find(&entries, "other.dll", "same"), None);
        assert_eq!(find(&entries, "apié", "Same"), None);
        assert_eq!(find(&entries, "api", "Same"), None);
    }

    #[test]
    fn indexed_lookup_matches_original_registry_scan() {
        for module in registry() {
            for &pattern in module.dlls {
                let dll = pattern.replace('*', "l1-2-0.dll").to_ascii_uppercase();
                for name in module.exports.iter().map(|e| e.name).chain(["", "unknown"]) {
                    let expected = original_lookup(&dll, name);
                    assert_eq!(lookup(&dll, name), expected, "{dll}!{name}");
                }
            }
        }
        assert!(lookup("gameinput.dll", "#1").is_some());
        assert!(lookup("ws2_32.dll", "connect").is_some());
        assert_eq!(lookup("kernel32.dll", "connect"), None);
    }

    #[test]
    #[ignore = "run in release mode with --ignored --nocapture"]
    fn benchmark_import_lookup() {
        use std::hint::black_box;
        use std::time::Instant;

        let mut queries = Vec::new();
        for m in registry() {
            let dll = m.dlls[0].replace('*', "l1-2-0.dll");
            for e in &m.exports {
                queries.push((dll.clone(), e.name));
            }
            queries.push((dll, "unknown"));
        }
        for (dll, name) in &queries {
            assert_eq!(original_lookup(dll, name), lookup(dll, name));
        }
        let measure = |resolve: fn(&str, &str) -> Option<usize>| {
            let start = Instant::now();
            for _ in 0..2000 {
                for (dll, name) in &queries {
                    black_box(resolve(black_box(dll), black_box(name)));
                }
            }
            start.elapsed().as_nanos() as f64 / (2000 * queries.len()) as f64
        };
        eprintln!(
            "{} queries, warm ns/lookup: original {:.1}, indexed {:.1}",
            queries.len(),
            measure(original_lookup),
            measure(lookup),
        );
    }
}
