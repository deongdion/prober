//! Method IR: control-flow graph, dominators, SSA form, and their verifiers.

pub mod cfg;
pub mod dom;
#[cfg(test)]
mod review_tests;
pub mod sem;
pub mod ssa;
pub mod vars;

use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
    time::Instant,
};

use rayon::prelude::*;

use crate::{Result, dex::DexFile};

/// Result of building and verifying the IR of every method body.
#[derive(Debug, Default)]
pub struct IrCheck {
    pub methods: u64,
    pub blocks: u64,
    pub phis: u64,
    pub insns: u64,
    pub unreachable_insns: u64,
    /// Methods too large for the data-flow check of the SSA verifier.
    pub unchecked: u64,
    /// Methods whose code is not a valid graph (malformed or unverifiable code).
    pub cfg_errors: u64,
    /// Methods beyond the analysis limits.
    pub too_large: u64,
    /// Methods failing a verifier: these are IR bugs.
    pub verify_failures: Vec<(String, String)>,
    /// Methods reading a register no write reaches.
    pub undefined: Vec<String>,
    pub build_ms: f64,
    pub largest_method_ms: f64,
    pub largest_method: String,
    /// Some CFG errors, for inspection.
    pub cfg_error_samples: Vec<(String, String)>,
    /// Primitive kinds (`types::infer`) of the values something reads.
    pub kinds: KindCheck,
    pub refs: RefCheck,
    pub vars: VarCheck,
}

/// Variables out of SSA (`vars::merge`).
#[derive(Debug, Default)]
pub struct VarCheck {
    /// Values given a variable (calls' results and wide halves aside), the variables
    /// they make, and those there would be if every phi took its arguments' variables.
    pub values: u64,
    pub variables: u64,
    pub webs: u64,
    /// Phi arguments, and what became of them (see [`vars::Vars`]).
    pub args: u64,
    pub joined: u64,
    pub undefined: u64,
    pub interfering: u64,
    pub kinds_apart: u64,
    pub types_apart: u64,
    /// Methods past the work limit, and their phis' defined arguments.
    pub too_large: u64,
    pub left: u64,
    /// Arguments copied as of another kind, by the kinds of phi and argument (a
    /// literal's as `lit` and the kinds it may be).
    pub kind_pairs: std::collections::BTreeMap<String, u64>,
    pub ms: f64,
}

/// What the first stage of type inference made of the values something reads.
#[derive(Debug, Default)]
pub struct KindCheck {
    /// Values read, literals aside.
    pub values: u64,
    /// Of those, values left with more than one kind, by kind set.
    pub ambiguous: std::collections::BTreeMap<u8, u64>,
    /// Of those, values whose reads do not settle their kind either, by kind set.
    pub guessed: std::collections::BTreeMap<u8, u64>,
    /// Literals read.
    pub literals: u64,
    /// Methods with a kind conflict, and some of them with where.
    pub conflict_methods: u64,
    pub conflict_samples: Vec<(String, String)>,
    /// Instructions whose operands did not match what they name.
    pub unmodeled: u64,
    pub ms: f64,
}

/// Reference types (`reftypes::infer`) of the values read as references.
#[derive(Debug, Default)]
pub struct RefCheck {
    /// References read (not `null` constants).
    pub values: u64,
    /// Of those, values no type is named for (`null` only, or `invoke-custom`).
    pub untyped: u64,
    /// Untyped values by what defines them.
    pub untyped_by: std::collections::BTreeMap<String, u64>,
    /// Of the typed, those typed `Object`, and by what defines them.
    pub object: u64,
    pub object_by: std::collections::BTreeMap<String, u64>,
    /// Phis joining different types, and those left `Object` by an unknown class.
    pub joins: u64,
    pub unknown_joins: u64,
    /// Methods whose types still changed when the rounds ran out, and (apart) those whose
    /// reads would still type a value after the last round of typing from reads.
    pub capped: u64,
    pub read_capped: u64,
    /// Values typed from their reads, and of those, the ones read as unrelated types and
    /// the ones an unknown class leaves open.
    pub from_reads: u64,
    pub read_conflicts: u64,
    pub read_unknown: u64,
    pub ms: f64,
}

/// Builds and verifies the CFG, dominators and SSA form of every method in `input`.
pub fn check(input: &[PathBuf]) -> Result<IrCheck> {
    let loaded = crate::input::load_all(input)?;
    let t = Instant::now();
    let counts: [AtomicU64; 8] = Default::default();
    let kinds = std::sync::Mutex::new(KindCheck::default());
    let refs = std::sync::Mutex::new(RefCheck::default());
    let vars = std::sync::Mutex::new(VarCheck::default());
    let hierarchy = {
        let types: Vec<Vec<Box<str>>> = loaded
            .dexes
            .iter()
            .map(|dex| {
                (0..dex.type_count())
                    .map(|i| match dex.type_descriptor(i) {
                        Ok(d) => crate::dex::descriptor_to_java(&d)
                            .into_owned()
                            .into_boxed_str(),
                        Err(_) => format!("type@{i}").into_boxed_str(),
                    })
                    .collect()
            })
            .collect();
        let clsp = std::sync::Arc::new(crate::clsp::Classpath::core()?);
        crate::hierarchy::Hierarchy::build(&loaded.dexes, &types, clsp, false)
    };
    let failures =
        std::sync::Mutex::new((Vec::new(), Vec::new(), Vec::new(), (0f64, String::new())));
    let jobs: Vec<(&DexFile, u32)> = loaded
        .dexes
        .iter()
        .flat_map(|d| (0..d.class_def_count()).map(move |c| (d, c)))
        .collect();
    jobs.par_iter().for_each(|&(dex, c)| {
        let Ok(def) = dex.class_def(c) else { return };
        let Ok(data) = dex.class_data(def.class_data_off) else {
            return;
        };
        for m in data.direct_methods.iter().chain(&data.virtual_methods) {
            if m.code_off == 0 {
                continue;
            }
            let Ok(code) = dex.code_item(m.code_off) else {
                continue;
            };
            counts[0].fetch_add(1, Relaxed);
            let name = || {
                let mid = dex.method(m.method).ok();
                let cls = mid
                    .and_then(|x| dex.type_descriptor(x.class).ok())
                    .unwrap_or_default();
                let n = mid
                    .and_then(|x| dex.string(x.name).ok())
                    .unwrap_or_default();
                format!("{}: {cls}->{n}", dex.name())
            };
            let tm = Instant::now();
            let cfg = match cfg::Cfg::build(&code) {
                Ok(c) => c,
                Err(cfg::CfgError::TooLarge) => {
                    counts[7].fetch_add(1, Relaxed);
                    continue;
                }
                Err(e) => {
                    counts[4].fetch_add(1, Relaxed);
                    let mut f = failures.lock().unwrap_or_else(|e| e.into_inner());
                    if f.2.len() < 20 {
                        f.2.push((name(), e.to_string()));
                    }
                    continue;
                }
            };
            let dom = dom::Dom::new(&cfg);
            let Some(ssa) = ssa::Ssa::try_build(&cfg, &dom) else {
                counts[7].fetch_add(1, Relaxed);
                continue;
            };
            let ms = tm.elapsed().as_secs_f64() * 1000.0;
            let r = cfg
                .verify()
                .and_then(|_| dom.verify(&cfg))
                .and_then(|_| ssa.verify(&cfg, &dom));
            counts[1].fetch_add(cfg.blocks.len() as u64, Relaxed);
            counts[2].fetch_add(ssa.phis.len() as u64, Relaxed);
            counts[3].fetch_add(cfg.insns.len() as u64, Relaxed);
            counts[5].fetch_add(cfg.unreachable as u64, Relaxed);
            if !ssa::Ssa::fully_checked(&cfg) {
                counts[6].fetch_add(1, Relaxed);
            }
            let tk = Instant::now();
            // A method that cannot be read takes and returns anything.
            let sig = crate::types::Lookup::method(dex, m.method).unwrap_or(crate::types::Sig {
                params: Vec::new(),
                ret: crate::types::kind::ALL,
            });
            let params = crate::types::param_kinds(m.access_flags & 0x8 != 0, &sig);
            let k = crate::types::infer(&cfg, &ssa, dex, &params, sig.ret);
            let kms = tk.elapsed().as_secs_f64() * 1000.0;
            let mut read = vec![false; ssa.values.len()];
            for &v in ssa.uses.iter().chain(ssa.phis.iter().flat_map(|p| &p.args)) {
                read[v as usize] = true;
            }
            {
                let mut kc = kinds.lock().unwrap_or_else(|e| e.into_inner());
                kc.ms += kms;
                kc.unmodeled += k.unmodeled as u64;
                for (v, &mask) in k.of.iter().enumerate() {
                    if !read[v] || matches!(ssa.values[v].def, ssa::Def::Undef) {
                        continue;
                    }
                    if k.literal[v] {
                        kc.literals += 1;
                        continue;
                    }
                    kc.values += 1;
                    if mask.count_ones() > 1 {
                        *kc.ambiguous.entry(mask).or_default() += 1;
                    }
                    if k.guessed[v] {
                        *kc.guessed.entry(mask).or_default() += 1;
                    }
                }
                if let Some(c) = k.conflicts.first() {
                    kc.conflict_methods += 1;
                    if kc.conflict_samples.len() < 20 {
                        let at = c.insn.map_or(String::from("a phi"), |i| {
                            let x = &cfg.insns[i as usize];
                            format!("{:#x} op {:#04x}", x.offset, x.opcode)
                        });
                        kc.conflict_samples.push((
                            name(),
                            format!("v{} ({at})", ssa.values[c.value as usize].reg),
                        ));
                    }
                }
            }
            let tr = Instant::now();
            let ptypes = crate::reftypes::param_types(dex, m.method, m.access_flags & 0x8 != 0)
                .unwrap_or_default();
            let rret = crate::reftypes::RefLookup::method_ret(dex, m.method)
                .and_then(|t| crate::reftypes::RefLookup::type_desc(dex, t));
            let rm = crate::reftypes::Method {
                params: &ptypes,
                ret: rret.as_deref(),
                tries: &code.tries,
            };
            let rt = crate::reftypes::infer(&cfg, &ssa, &k, dex, &hierarchy, &rm);
            let rms = tr.elapsed().as_secs_f64() * 1000.0;
            {
                let mut rc = refs.lock().unwrap_or_else(|e| e.into_inner());
                rc.ms += rms;
                rc.joins += rt.joins as u64;
                rc.unknown_joins += rt.unknown_joins as u64;
                rc.capped += rt.capped as u64;
                rc.read_capped += rt.read_capped as u64;
                rc.from_reads += rt.from_reads as u64;
                rc.read_conflicts += rt.read_conflicts as u64;
                rc.read_unknown += rt.read_unknown as u64;
                for (v, &was_read) in read.iter().enumerate() {
                    // A call's result is counted where `move-result` takes it.
                    if !was_read
                        || ssa.values[v].reg == cfg.registers
                        || k.literal[v]
                        || k.kind[v] != crate::types::kind::L
                        || matches!(ssa.values[v].def, ssa::Def::Undef)
                    {
                        continue;
                    }
                    rc.values += 1;
                    let by = || match ssa.values[v].def {
                        ssa::Def::Insn(i) => format!("op {:#04x}", cfg.insns[i as usize].opcode),
                        ssa::Def::Phi(_) => "a phi".to_string(),
                        ssa::Def::Param => "a parameter".to_string(),
                        ssa::Def::Undef => "nothing".to_string(),
                    };
                    match rt.get(v as u32) {
                        None => {
                            rc.untyped += 1;
                            *rc.untyped_by.entry(by()).or_default() += 1;
                        }
                        Some("Ljava/lang/Object;") => {
                            rc.object += 1;
                            *rc.object_by.entry(by()).or_default() += 1;
                        }
                        Some(_) => {}
                    }
                }
            }
            let tv = Instant::now();
            let vs = vars::merge(&cfg, &ssa, &k, &rt);
            let vms = tv.elapsed().as_secs_f64() * 1000.0;
            {
                let mut vc = vars.lock().unwrap_or_else(|e| e.into_inner());
                vc.ms += vms;
                let mut seen = std::collections::HashSet::new();
                for (v, &x) in vs.of.iter().enumerate() {
                    if x != u32::MAX && ssa.values[v].reg != cfg.registers {
                        vc.values += 1;
                        seen.insert(x);
                    }
                }
                vc.variables += seen.len() as u64;
                vc.webs += (seen.len() as u64).saturating_sub((vs.count - vs.webs) as u64);
                vc.args += vs.args as u64;
                vc.joined += vs.joined as u64;
                vc.undefined += vs.undefined as u64;
                vc.interfering += vs.interfering as u64;
                vc.kinds_apart += vs.kinds_apart as u64;
                vc.types_apart += vs.types_apart as u64;
                vc.too_large += vs.too_large as u64;
                vc.left += vs.left as u64;
                let show = |v: u32| {
                    let v = v as usize;
                    let at = |x: &[u8]| x.get(v).copied().unwrap_or(0);
                    if k.literal.get(v).copied().unwrap_or(false) {
                        format!("lit {:#x}", at(&k.of))
                    } else {
                        format!("{:#x}", at(&k.kind))
                    }
                };
                for &(p, a) in &vs.kind_samples {
                    *vc.kind_pairs
                        .entry(format!("phi {} <- {}", show(p), show(a)))
                        .or_default() += 1;
                }
            }
            let undef = ssa.undefined_uses() > 0;
            if r.is_err() || undef || ms > 50.0 {
                let mut f = failures.lock().unwrap_or_else(|e| e.into_inner());
                if let Err(e) = r {
                    f.0.push((name(), e));
                }
                if undef {
                    let (r, at) = ssa.first_undefined(&cfg).unwrap_or_default();
                    f.1.push(format!(
                        "{} (v{r} at {at}; {} registers, {} ins)",
                        name(),
                        cfg.registers,
                        cfg.ins
                    ));
                }
                if ms > f.3.0 {
                    f.3 = (ms, name());
                }
            }
        }
    });
    let (verify_failures, undefined, cfg_error_samples, (largest_method_ms, largest_method)) =
        failures.into_inner().unwrap_or_else(|e| e.into_inner());
    Ok(IrCheck {
        methods: counts[0].load(Relaxed),
        blocks: counts[1].load(Relaxed),
        phis: counts[2].load(Relaxed),
        insns: counts[3].load(Relaxed),
        cfg_errors: counts[4].load(Relaxed),
        unreachable_insns: counts[5].load(Relaxed),
        unchecked: counts[6].load(Relaxed),
        too_large: counts[7].load(Relaxed),
        verify_failures,
        undefined,
        build_ms: t.elapsed().as_secs_f64() * 1000.0,
        largest_method_ms,
        largest_method,
        cfg_error_samples,
        kinds: kinds.into_inner().unwrap_or_else(|e| e.into_inner()),
        refs: refs.into_inner().unwrap_or_else(|e| e.into_inner()),
        vars: vars.into_inner().unwrap_or_else(|e| e.into_inner()),
    })
}

#[cfg(test)]
mod tests {
    use super::{
        cfg::Cfg,
        dom::Dom,
        ssa::{Def, Ssa},
    };
    use crate::dex::{CatchHandler, CodeItem, TryBlock, insn::Insns};

    fn code(units: &[u16], registers: u16, tries: Vec<TryBlock>) -> (Vec<u8>, u16, Vec<TryBlock>) {
        (
            units.iter().flat_map(|u| u.to_le_bytes()).collect(),
            registers,
            tries,
        )
    }

    fn build(c: &(Vec<u8>, u16, Vec<TryBlock>)) -> (Cfg, Dom, Ssa) {
        let item = CodeItem {
            registers: c.1,
            ins: 0,
            outs: 0,
            debug_info_off: 0,
            insns: Insns {
                bytes: &c.0,
                file_offset: 0,
            },
            tries: c.2.clone(),
        };
        let cfg = Cfg::build(&item).expect("cfg");
        let dom = Dom::new(&cfg);
        let ssa = Ssa::build(&cfg, &dom);
        cfg.verify().expect("verify cfg");
        dom.verify(&cfg).expect("verify dom");
        ssa.verify(&cfg, &dom).expect("verify ssa");
        (cfg, dom, ssa)
    }

    #[test]
    fn loop_gets_a_phi() {
        // const/4 v0, 0; L: add-int/lit8 v0, v0, 1; if-nez v0, L; return-void
        let c = code(
            &[0x0012, 0x00d8, 0x0100, 0x0039, 0xfffe, 0x000e],
            1,
            Vec::new(),
        );
        let (cfg, _, ssa) = build(&c);
        assert_eq!(cfg.blocks.len(), 4);
        assert_eq!(ssa.phis.len(), 1);
        let phi = &ssa.phis[0];
        let defs: Vec<Def> = phi
            .args
            .iter()
            .map(|&v| ssa.values[v as usize].def)
            .collect();
        assert!(defs.contains(&Def::Insn(0)) && defs.contains(&Def::Insn(1)));
        assert_eq!(ssa.undefined_uses(), 0);
    }

    #[test]
    fn handler_sees_registers_before_the_throw() {
        // const/4 v0, 1; const/4 v1, 0; try { div-int/2addr v0, v1 } const/4 v0, 2;
        // return v0; catch: move-exception v1; return v0
        let tries = vec![TryBlock {
            start: 2,
            count: 1,
            handlers: vec![CatchHandler {
                type_: None,
                addr: 5,
            }]
            .into(),
        }];
        let c = code(
            &[0x1012, 0x0112, 0x10b3, 0x2012, 0x000f, 0x010d, 0x000f],
            2,
            tries,
        );
        let (cfg, _, ssa) = build(&c);
        // The handler's `return v0` reads the first constant, not the division.
        let last = cfg.insns.len() - 1;
        // (through a phi with the one argument from the exception edge).
        let mut v = ssa.uses[ssa.use_at[last] as usize];
        if let Def::Phi(_) = ssa.values[v as usize].def {
            let phi = ssa.phis.iter().find(|p| p.value == v).expect("phi");
            assert_eq!(phi.args.len(), 1);
            v = phi.args[0];
        }
        assert_eq!(ssa.values[v as usize].def, Def::Insn(0));
        // The normal path reads the constant 2.
        let v = ssa.uses[ssa.use_at[last - 2] as usize];
        assert_eq!(ssa.values[v as usize].def, Def::Insn(3));
    }

    #[test]
    fn falling_off_the_end_is_an_error() {
        let c = code(&[0x0012], 1, Vec::new());
        let item = CodeItem {
            registers: 1,
            ins: 0,
            outs: 0,
            debug_info_off: 0,
            insns: Insns {
                bytes: &c.0,
                file_offset: 0,
            },
            tries: Vec::new(),
        };
        assert!(Cfg::build(&item).is_err());
    }
}
