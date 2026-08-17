use std::{array, mem, sync::Arc};

use anyhow::{Context, Result};
use lockfree::collections::stack::linked::hp::Stack;
use lockfree_fuzzing_core::seed::{Seed, SeedDistr};
use lockfree_fuzzing_targets::ThreadManager;
use rand::{
    Rng,
    RngExt,
    distr::{Distribution, Uniform},
};

fn main() -> Result<()> {
    lockfree_fuzzing_targets::launch(&ProgramDistr::default(), |program| {
        let program = Arc::new(program);
        let stack = Stack::new();
        let thread_manager = ThreadManager::new(program.data.max_threads);
        for _ in 0 .. program.data.init_threads {
            let stack = stack.clone();
            if let Some(slot) = thread_manager.alloc_slot() {
                let program = program.clone();
                let thread_manager = thread_manager.clone();
                slot.spawn(|| {
                    execute_thread(stack, thread_manager, program, 0)
                });
            }
        }
        drop(stack);
        thread_manager.join_all()
    })
}

fn execute_thread(
    mut stack: Stack<Elem>,
    thread_manager: ThreadManager,
    program: Arc<Program>,
    start: usize,
) -> Result<()> {
    let mut rng = program.local_seed.make_rng();
    for _ in 0 .. start {
        rng.next_u32();
    }

    let elem_distr =
        Uniform::new_inclusive(program.data.min_elem, program.data.max_elem)
            .context("failed to initialize elem distribution")?;
    let mut registers: Box<[Elem]> =
        elem_distr.sample_iter(&mut rng).take(program.data.registers).collect();

    for (k, instr) in program.code.instrs[start ..].iter().copied().enumerate()
    {
        let label = start + k;
        match instr {
            Instr::LoadConst { dest, src } => {
                registers[dest] = src;
            },
            Instr::PushReg { src } => {
                stack.push(registers[src]);
            },
            Instr::PushConst { src } => {
                stack.push(src);
            },
            Instr::Pop { dest } => {
                if let Some(elem) = stack.pop() {
                    assert!(
                        elem <= program.data.max_elem,
                        "{} should be <= {}",
                        elem,
                        program.data.max_elem,
                    );
                    assert!(
                        elem >= program.data.min_elem,
                        "{} should be >= {}",
                        elem,
                        program.data.min_elem,
                    );
                    registers[dest] = elem;
                }
            },
            Instr::PopDiscard => {
                if let Some(elem) = stack.pop() {
                    assert!(
                        elem <= program.data.max_elem,
                        "{} should be <= {}",
                        elem,
                        program.data.max_elem,
                    );
                    assert!(
                        elem >= program.data.min_elem,
                        "{} should be >= {}",
                        elem,
                        program.data.min_elem,
                    );
                }
            },
            Instr::Fork => {
                if let Some(slot) = thread_manager.alloc_slot() {
                    let stack = stack.clone();
                    let program = program.clone();
                    let thread_manager = thread_manager.clone();
                    let start = label + 1;
                    slot.spawn(move || {
                        execute_thread(stack, thread_manager, program, start)
                    });
                }
            },
        }
    }

    Ok(())
}

type Weight = u64;

type Elem = i32;
type Register = usize;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Program {
    data: Data,
    code: Code,
    local_seed: Seed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ProgramDistr {
    data_distr: DataDistr,
    instr_type_distr: InstrTypeDistr,
    min_instrs: usize,
    max_instrs: usize,
}

impl Default for ProgramDistr {
    fn default() -> Self {
        Self {
            data_distr: DataDistr::default(),
            instr_type_distr: InstrTypeDistr::default(),
            min_instrs: 2,
            max_instrs: 10_000,
        }
    }
}

impl Distribution<Program> for ProgramDistr {
    fn sample<R>(&self, rng: &mut R) -> Program
    where
        R: Rng + ?Sized,
    {
        let data = self.data_distr.sample(rng);
        let instr_distr =
            InstrDistr { data, type_distr: self.instr_type_distr };
        let code_distr = CodeDistr {
            instr_distr,
            min_instrs: self.min_instrs,
            max_instrs: self.max_instrs,
        };
        let code = code_distr.sample(rng);
        let thread_seed = SeedDistr.sample(rng);
        Program { data, code, local_seed: thread_seed }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Data {
    registers: usize,
    init_threads: usize,
    max_threads: usize,
    min_elem: Elem,
    max_elem: Elem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DataDistr {
    min_registers: usize,
    max_registers: usize,
    min_init_threads: usize,
    min_max_threads: usize,
    max_max_threads: usize,
    min_min_elem: Elem,
    max_min_elem: Elem,
    min_max_elem: Elem,
    max_max_elem: Elem,
}

impl Default for DataDistr {
    fn default() -> Self {
        Self {
            min_registers: 1,
            max_registers: 255,
            min_init_threads: 1,
            min_max_threads: 1,
            max_max_threads: 8,
            min_min_elem: -2048,
            max_min_elem: 512,
            min_max_elem: -512,
            max_max_elem: 2048,
        }
    }
}

impl Distribution<Data> for DataDistr {
    fn sample<R>(&self, rng: &mut R) -> Data
    where
        R: Rng + ?Sized,
    {
        let registers =
            rng.random_range(self.min_registers ..= self.max_registers);
        let max_threads =
            rng.random_range(self.min_max_threads ..= self.max_max_threads);
        let mut min_elem =
            rng.random_range(self.min_min_elem ..= self.max_min_elem);
        let mut max_elem =
            rng.random_range(self.min_max_elem ..= self.max_max_elem);

        if min_elem > max_elem {
            mem::swap(&mut min_elem, &mut max_elem);
        }

        let init_threads =
            rng.random_range(self.min_init_threads ..= max_threads);

        Data { registers, max_threads, init_threads, min_elem, max_elem }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Code {
    instrs: Vec<Instr>,
}

#[derive(Debug, Clone)]
struct CodeDistr {
    instr_distr: InstrDistr,
    min_instrs: usize,
    max_instrs: usize,
}

impl Distribution<Code> for CodeDistr {
    fn sample<R>(&self, rng: &mut R) -> Code
    where
        R: Rng + ?Sized,
    {
        let size = rng.random_range(self.min_instrs ..= self.max_instrs);
        let instrs = rng.sample_iter(&self.instr_distr).take(size).collect();
        Code { instrs }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InstrType {
    LoadConst,
    PushConst,
    PushReg,
    Pop,
    PopDiscard,
    Fork,
}

impl InstrType {
    pub const COUNT: usize = 6;
    pub const ALL: [Self; Self::COUNT] = [
        Self::LoadConst,
        Self::PushConst,
        Self::PushReg,
        Self::Pop,
        Self::PopDiscard,
        Self::Fork,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct InstrTypeDistr {
    cdf_weights: [Weight; InstrType::COUNT],
}

impl Default for InstrTypeDistr {
    fn default() -> Self {
        Self::new(|typ| match typ {
            InstrType::LoadConst => 2,
            InstrType::PushConst => 3,
            InstrType::PushReg => 6,
            InstrType::Pop => 5,
            InstrType::PopDiscard => 2,
            InstrType::Fork => 1,
        })
    }
}

impl InstrTypeDistr {
    pub fn new<F>(mut pdf: F) -> Self
    where
        F: FnMut(InstrType) -> Weight,
    {
        let mut curr_weight = 0;
        let cdf_weights = array::from_fn(|i| {
            curr_weight += pdf(InstrType::ALL[i]);
            curr_weight
        });
        Self { cdf_weights }
    }
}

impl Distribution<InstrType> for InstrTypeDistr {
    fn sample<R>(&self, rng: &mut R) -> InstrType
    where
        R: Rng + ?Sized,
    {
        let total = self.cdf_weights[self.cdf_weights.len() - 1];
        let sampled_weight = rng.random_range(0 .. total);
        for (i, candidate_weight) in self.cdf_weights.into_iter().enumerate() {
            if sampled_weight < candidate_weight {
                return InstrType::ALL[i];
            }
        }
        panic!("sampled weight {sampled_weight} is out of requested bounds")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Instr {
    LoadConst { dest: Register, src: Elem },
    PushConst { src: Elem },
    PushReg { src: Register },
    Pop { dest: Register },
    PopDiscard,
    Fork,
}

#[derive(Debug, Clone)]
struct InstrDistr {
    data: Data,
    type_distr: InstrTypeDistr,
}

impl Distribution<Instr> for InstrDistr {
    fn sample<R>(&self, rng: &mut R) -> Instr
    where
        R: Rng + ?Sized,
    {
        let typ = self.type_distr.sample(rng);
        match typ {
            InstrType::LoadConst => {
                let dest = rng.random_range(0 .. self.data.registers);
                let src =
                    rng.random_range(self.data.min_elem ..= self.data.max_elem);
                Instr::LoadConst { dest, src }
            },
            InstrType::PushConst => {
                let src =
                    rng.random_range(self.data.min_elem ..= self.data.max_elem);
                Instr::PushConst { src }
            },
            InstrType::PushReg => {
                let src = rng.random_range(0 .. self.data.registers);
                Instr::PushReg { src }
            },
            InstrType::Pop => {
                let dest = rng.random_range(0 .. self.data.registers);
                Instr::Pop { dest }
            },
            InstrType::PopDiscard => Instr::PopDiscard,
            InstrType::Fork => Instr::Fork,
        }
    }
}
