//! Bind CLI inputs as declarations in the root scope. A symbolic pass follows
//! references through lexical calls without inventing an execution for check.
use super::{Binding, Builder, Origin, located, syntax};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Node,
    Operation,
    Unconstrained,
}

#[derive(Debug)]
pub struct Interface {
    pub parameters: Vec<(String, Kind)>,
    /// Initial-value declarations in the interface file, excluding its callees.
    pub private_nodes: usize,
}

pub(super) enum Mode<'a> {
    Root,
    Inspect,
    Arguments(&'a [String]),
}

#[derive(Default)]
pub(super) struct Inputs {
    pub parameters: Vec<(String, Kind)>,
    pub private_nodes: usize,
    pub symbolic: bool,
}

impl Inputs {
    pub fn require(&mut self, binding: &Binding, expected: Kind) -> Result<(), String> {
        let Some(index) = binding.parameter else {
            return Ok(());
        };
        let (name, kind) = &mut self.parameters[index];
        if !self.symbolic {
            return Err(format!("missing argument {name}"));
        }
        if *kind != Kind::Unconstrained && *kind != expected {
            return Err(format!("parameter {name} used as both node and operation"));
        }
        *kind = expected;
        Ok(())
    }
}

// A CLI alias must resolve to a supplied value. Resolve chains iteratively so
// argument order is irrelevant and a cycle cannot overflow the call stack.
pub fn values<'a>(
    names: &[String],
    args: &'a [String],
) -> Result<Vec<Option<(&'a str, bool)>>, String> {
    let ids: HashMap<_, _> = names
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i))
        .collect();
    let named = args.first().is_some_and(|a| a.contains('='));
    let mut raw = vec![None; names.len()];
    let mut kind = vec![None; names.len()];
    for (i, arg) in args.iter().enumerate() {
        let (index, value) = match (named, arg.split_once('=')) {
            (true, Some((key, v))) => (
                *ids.get(key)
                    .ok_or_else(|| format!("unknown parameter {key}"))?,
                v,
            ),
            (false, None) if i < names.len() => (i, arg.as_str()),
            (false, None) => return Err(format!("expected at most {} arguments", names.len())),
            _ => return Err("cannot mix positional and named arguments".into()),
        };
        if raw[index].replace(value).is_some() {
            return Err(format!("duplicate argument {}", names[index]));
        }
        if syntax::natural(value) {
            kind[index] = Some(true);
        } else if value == "HALT" {
            kind[index] = Some(false);
        } else if !ids.contains_key(value) {
            return Err(format!(
                "invalid value for {}: expected a natural number, HALT or another parameter",
                names[index]
            ));
        }
    }
    let mut seen = vec![false; names.len()];
    for i in 0..names.len() {
        if raw[i].is_none() || kind[i].is_some() {
            continue;
        }
        let mut chain = Vec::new();
        let mut j = i;
        while kind[j].is_none() {
            if seen[j] {
                return Err(format!("cyclic argument alias at {}", names[j]));
            }
            seen[j] = true;
            chain.push(j);
            let name = raw[j].ok_or_else(|| format!("missing alias target {}", names[j]))?;
            j = ids[name];
        }
        for k in chain {
            kind[k] = kind[j];
        }
    }
    Ok(raw.into_iter().zip(kind).map(|(v, k)| v.zip(k)).collect())
}

impl Builder<'_> {
    pub(super) fn root_inputs(
        &mut self,
        names: &[String],
        origin: &Origin,
    ) -> Result<Vec<Binding>, String> {
        let args = match self.mode {
            Mode::Root => return Ok(vec![]),
            Mode::Inspect => {
                self.inputs.symbolic = !names.is_empty();
                &[][..]
            }
            Mode::Arguments(args) => args,
        };
        let values = values(names, args).map_err(|e| located(origin, e))?;
        let mut bindings = Vec::new();
        for (i, (name, value)) in names.iter().zip(values).enumerate() {
            self.inputs
                .parameters
                .push((name.clone(), Kind::Unconstrained));
            if let Some((rhs, node)) = value {
                if node {
                    if syntax::natural(rhs) {
                        self.root_nodes.start += 1;
                    } else {
                        self.root_aliases.start += 1;
                    }
                }
                self.emit(origin, name, rhs)?;
            }
            bindings.push(Binding {
                text: name.clone(),
                node: value.is_some_and(|(_, node)| node),
                parameter: value.is_none().then_some(i),
            });
        }
        Ok(bindings)
    }
}

/// Propagate an unknown root parameter through simple aliases, including
/// forward declarations. NEXT and calls are always control targets.
pub(super) fn alias_parameters<'a>(
    decls: &[syntax::Decl<'a>],
    symbols: &HashMap<String, Binding>,
) -> HashMap<&'a str, usize> {
    let mut reverse: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut todo = Vec::new();
    for d in decls {
        if let Some(name) = d.name
            && syntax::identifier(d.body)
        {
            if let Some(p) = symbols.get(d.body).and_then(|b| b.parameter) {
                todo.push((name, p));
            } else {
                reverse.entry(d.body).or_default().push(name);
            }
        }
    }
    let mut result = HashMap::new();
    while let Some((name, p)) = todo.pop() {
        result.insert(name, p);
        if let Some(aliases) = reverse.remove(name) {
            todo.extend(aliases.into_iter().map(|n| (n, p)));
        }
    }
    result
}
