use crate::rng::Rng;
use crate::to_output::ToOutput;

type Validator<T> = Box<dyn Fn(&T) + Send + Sync>;

pub struct Generator<T> {
    pub build: Box<dyn Fn(&mut Rng) -> T + Send + Sync>,
    /// How many tests it contributes up front.
    pub count: usize,
    /// Always gives the same test, which comes first in its subtask and is no use to the hunt.
    pub is_fixed: bool,
}

pub struct Subtask<T: ToOutput> {
    pub(crate) name: String,
    pub(crate) points: u32,
    pub(crate) generators: Vec<Generator<T>>,
    pub(crate) validator: Option<Validator<T>>,
}

impl<T: ToOutput> Subtask<T> {
    #[must_use]
    pub fn new(points: u32, name: &str) -> Self {
        Self {
            name: name.to_owned(),
            points,
            generators: Vec::new(),
            validator: None,
        }
    }

    /// A generator that contributes `count` tests up front; with zero it only hunts for tests that
    /// break partial solutions. All of its randomness has to come from the `Rng`.
    #[must_use]
    pub fn test<F: Fn(&mut Rng) -> T + Send + Sync + 'static>(mut self, count: usize, generator: F) -> Self {
        self.generators.push(Generator {
            build: Box::new(generator),
            count,
            is_fixed: false,
        });
        self
    }

    /// One test, always the same. A subtask's fixed tests come before its others, in the order given.
    #[must_use]
    pub fn fixed_test(mut self, test: T) -> Self
    where
        T: Clone + Send + Sync + 'static,
    {
        self.generators.push(Generator {
            build: Box::new(move |_rng| test.clone()),
            count: 1,
            is_fixed: true,
        });
        self
    }

    /// Is given every generated test and panics on one outside the constraints.
    #[must_use]
    pub fn validator<F: Fn(&T) + Send + Sync + 'static>(mut self, validator: F) -> Self {
        self.validator = Some(Box::new(validator));
        self
    }
}
