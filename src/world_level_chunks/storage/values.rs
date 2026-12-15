use crate::nbt::{Compound, NbtString, Tag};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueProblem {
    pub path: String,
    pub message: String,
}

type Reporter<'a> = &'a dyn Fn(ValueProblem);
fn ignore(_: ValueProblem) {}

#[derive(Debug)]
pub struct CodecError<T> {
    pub message: String,
    pub partial: Option<T>,
}

pub trait ValueCodec<T, C = ()> {
    fn decode(&self, tag: &Tag, context: &C) -> Result<T, CodecError<T>>;
    fn encode(&self, value: &T, context: &C) -> Result<Tag, CodecError<Tag>>;
}

pub trait MapCodec<T, C = ()> {
    fn decode(&self, tag: &Compound, context: &C) -> Result<T, CodecError<T>>;
    fn encode(&self, value: &T, context: &C) -> Result<Compound, CodecError<Compound>>;
}

pub struct ValueInputContextHelper<'a, C = ()> {
    lookup: &'a C,
}

impl<'a, C> ValueInputContextHelper<'a, C> {
    pub fn new(lookup: &'a C) -> Self {
        Self { lookup }
    }
    pub fn lookup(&self) -> &'a C {
        self.lookup
    }
    pub fn empty(&self) -> TagValueInput<'a, C> {
        TagValueInput {
            input: None,
            lookup: self.lookup,
            reporter: &ignore,
            path: String::new(),
        }
    }
    pub fn empty_list(&self) -> ValueInputList<'a, C> {
        ValueInputList {
            list: &[],
            input: self.empty(),
            name: "",
        }
    }
    pub fn empty_typed_list<T: 'a>(&self) -> TypedInputList<'a, T> {
        TypedInputList {
            is_empty: true,
            values: Box::new(std::iter::empty()),
        }
    }
}

pub trait ValueInput<'a, C: 'a = ()>: Sized {
    fn lookup(&self) -> &'a C;
    fn read<T>(&self, name: &str, codec: &impl ValueCodec<T, C>) -> Option<T>;
    fn read_map<T>(&self, codec: &impl MapCodec<T, C>) -> Option<T>;
    fn child(&self, name: &str) -> Option<Self>;
    fn child_or_empty(&self, name: &str) -> Self;
    fn children_list<'b>(&self, name: &'b str) -> Option<ValueInputList<'b, C>>
    where
        'a: 'b;
    fn children_list_or_empty<'b>(&self, name: &'b str) -> ValueInputList<'b, C>
    where
        'a: 'b;
    fn list<'b, T: 'b>(
        &self,
        name: &'b str,
        codec: &'b impl ValueCodec<T, C>,
    ) -> Option<TypedInputList<'b, T>>
    where
        'a: 'b;
    fn list_or_empty<'b, T: 'b>(
        &self,
        name: &'b str,
        codec: &'b impl ValueCodec<T, C>,
    ) -> TypedInputList<'b, T>
    where
        'a: 'b;
    fn get_boolean_or(&self, name: &str, default: bool) -> bool;
    fn get_byte_or(&self, name: &str, default: i8) -> i8;
    fn get_short_or(&self, name: &str, default: i16) -> i16;
    fn get_int(&self, name: &str) -> Option<i32>;
    fn get_int_or(&self, name: &str, default: i32) -> i32 {
        self.get_int(name).unwrap_or(default)
    }
    fn get_long(&self, name: &str) -> Option<i64>;
    fn get_long_or(&self, name: &str, default: i64) -> i64 {
        self.get_long(name).unwrap_or(default)
    }
    fn get_float_or(&self, name: &str, default: f32) -> f32;
    fn get_double_or(&self, name: &str, default: f64) -> f64;
    fn get_string(&self, name: &str) -> Option<&'a NbtString>;
    fn get_string_or(&self, name: &str, default: &'a NbtString) -> &'a NbtString {
        self.get_string(name).unwrap_or(default)
    }
    fn get_int_array(&self, name: &str) -> Option<&'a [i32]>;
}

pub struct TagValueInput<'a, C = ()> {
    pub input: Option<&'a Compound>,
    lookup: &'a C,
    reporter: Reporter<'a>,
    path: String,
}

impl<'a, C> TagValueInput<'a, C> {
    pub fn create(reporter: Reporter<'a>, lookup: &'a C, input: &'a Compound) -> Self {
        Self {
            input: Some(input),
            lookup,
            reporter,
            path: String::new(),
        }
    }

    pub fn from_compounds(
        reporter: Reporter<'a>,
        lookup: &'a C,
        inputs: &'a [Compound],
    ) -> impl Iterator<Item = Self> {
        inputs.iter().enumerate().map(move |(index, input)| {
            Self::create(reporter, lookup, input).child_with_path(input, format!("[{index}]"))
        })
    }

    fn field_path(&self, name: &str) -> String {
        field_path(&self.path, name)
    }

    fn child_with_path(&self, child: &'a Compound, path: String) -> Self {
        if child.is_empty() {
            return ValueInputContextHelper::new(self.lookup).empty();
        }
        Self {
            input: Some(child),
            lookup: self.lookup,
            reporter: self.reporter,
            path,
        }
    }

    fn field(&self, name: &str) -> Option<&'a Tag> {
        self.input?.get(name)
    }

    fn typed(&self, name: &str, expected: u8) -> Option<&'a Tag> {
        let tag = self.field(name)?;
        if tag.id() == expected {
            return Some(tag);
        }
        self.report(
            &self.field_path(name),
            format!("expected NBT type {expected}, found {}", tag.id()),
        );
        None
    }
    fn list_field(&self, name: &str) -> Option<&'a [Tag]> {
        match self.typed(name, 9)? {
            Tag::List(list) => Some(list),
            _ => None,
        }
    }
    fn number(&self, name: &str) -> Option<Number> {
        let tag = self.field(name)?;
        Some(match tag {
            Tag::Byte(v) => Number::Int(i64::from(*v)),
            Tag::Short(v) => Number::Int(i64::from(*v)),
            Tag::Int(v) => Number::Int(i64::from(*v)),
            Tag::Long(v) => Number::Int(*v),
            Tag::Float(v) => Number::Float(f32::from_bits(*v)),
            Tag::Double(v) => Number::Double(f64::from_bits(*v)),
            _ => {
                self.report(
                    &self.field_path(name),
                    format!("expected numeric NBT tag, found {}", tag.id()),
                );
                return None;
            }
        })
    }

    fn report(&self, path: &str, message: String) {
        (self.reporter)(ValueProblem {
            path: path.to_owned(),
            message,
        });
    }

    fn with_partial<T>(&self, path: &str, result: Result<T, CodecError<T>>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.report(path, error.message);
                error.partial
            }
        }
    }

    fn copy_for_list(&self) -> Self {
        Self {
            input: self.input,
            lookup: self.lookup,
            reporter: self.reporter,
            path: self.path.clone(),
        }
    }
}

impl<'a> TagValueInput<'a> {
    pub fn without_context(input: &'a Compound) -> Self {
        Self::create(&ignore, &(), input)
    }
}

enum Number {
    Int(i64),
    Float(f32),
    Double(f64),
}

impl Number {
    fn int(self) -> i32 {
        match self {
            Self::Int(v) => v as i32,
            Self::Float(v) => v.floor() as i32,
            Self::Double(v) => v.floor() as i32,
        }
    }
    fn long(self) -> i64 {
        match self {
            Self::Int(v) => v,
            Self::Float(v) => v as i64,
            Self::Double(v) => v.floor() as i64,
        }
    }
    fn float(self) -> f32 {
        match self {
            Self::Int(v) => v as f32,
            Self::Float(v) => v,
            Self::Double(v) => v as f32,
        }
    }
    fn double(self) -> f64 {
        match self {
            Self::Int(v) => v as f64,
            Self::Float(v) => f64::from(v),
            Self::Double(v) => v,
        }
    }
}

impl<'a, C: 'a> ValueInput<'a, C> for TagValueInput<'a, C> {
    fn lookup(&self) -> &'a C {
        self.lookup
    }

    fn read<T>(&self, name: &str, codec: &impl ValueCodec<T, C>) -> Option<T> {
        self.with_partial(
            &self.field_path(name),
            codec.decode(self.field(name)?, self.lookup),
        )
    }
    fn read_map<T>(&self, codec: &impl MapCodec<T, C>) -> Option<T> {
        self.with_partial(&self.path, codec.decode(self.input?, self.lookup))
    }

    fn child(&self, name: &str) -> Option<Self> {
        match self.typed(name, 10)? {
            Tag::Compound(child) => Some(self.child_with_path(child, self.field_path(name))),
            _ => None,
        }
    }
    fn child_or_empty(&self, name: &str) -> Self {
        self.child(name)
            .unwrap_or_else(|| ValueInputContextHelper::new(self.lookup).empty())
    }
    fn children_list<'b>(&self, name: &'b str) -> Option<ValueInputList<'b, C>>
    where
        'a: 'b,
    {
        Some(ValueInputList {
            list: self.list_field(name)?,
            input: self.copy_for_list(),
            name,
        })
    }
    fn children_list_or_empty<'b>(&self, name: &'b str) -> ValueInputList<'b, C>
    where
        'a: 'b,
    {
        self.children_list(name)
            .unwrap_or_else(|| ValueInputContextHelper::new(self.lookup).empty_list())
    }

    fn list<'b, T: 'b>(
        &self,
        name: &'b str,
        codec: &'b impl ValueCodec<T, C>,
    ) -> Option<TypedInputList<'b, T>>
    where
        'a: 'b,
    {
        let list = self.list_field(name)?;
        let input: TagValueInput<'b, C> = self.copy_for_list();
        let values = list.iter().enumerate().filter_map(move |(index, tag)| {
            let path = format!("{}[{index}]", input.field_path(name));
            input.with_partial(&path, codec.decode(tag, input.lookup))
        });
        Some(TypedInputList {
            is_empty: list.is_empty(),
            values: Box::new(values),
        })
    }

    fn list_or_empty<'b, T: 'b>(
        &self,
        name: &'b str,
        codec: &'b impl ValueCodec<T, C>,
    ) -> TypedInputList<'b, T>
    where
        'a: 'b,
    {
        self.list(name, codec)
            .unwrap_or_else(|| ValueInputContextHelper::new(self.lookup).empty_typed_list())
    }

    fn get_boolean_or(&self, name: &str, default: bool) -> bool {
        self.number(name).map_or(default, |v| v.int() as i8 != 0)
    }
    fn get_byte_or(&self, name: &str, default: i8) -> i8 {
        self.number(name).map_or(default, |v| v.int() as i8)
    }
    fn get_short_or(&self, name: &str, default: i16) -> i16 {
        self.number(name).map_or(default, |v| v.int() as i16)
    }
    fn get_int(&self, name: &str) -> Option<i32> {
        self.number(name).map(Number::int)
    }
    fn get_long(&self, name: &str) -> Option<i64> {
        self.number(name).map(Number::long)
    }
    fn get_float_or(&self, name: &str, default: f32) -> f32 {
        self.number(name).map_or(default, Number::float)
    }
    fn get_double_or(&self, name: &str, default: f64) -> f64 {
        self.number(name).map_or(default, Number::double)
    }

    fn get_string(&self, name: &str) -> Option<&'a NbtString> {
        match self.typed(name, 8)? {
            Tag::String(value) => Some(value),
            _ => None,
        }
    }
    fn get_int_array(&self, name: &str) -> Option<&'a [i32]> {
        match self.typed(name, 11)? {
            Tag::IntArray(value) => Some(value),
            _ => None,
        }
    }
}

pub struct ValueInputList<'a, C> {
    list: &'a [Tag],
    input: TagValueInput<'a, C>,
    name: &'a str,
}

impl<'a, C> ValueInputList<'a, C> {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
}

impl<'a, C: 'a> IntoIterator for ValueInputList<'a, C> {
    type Item = TagValueInput<'a, C>;
    type IntoIter = Box<dyn Iterator<Item = Self::Item> + 'a>;
    fn into_iter(self) -> Self::IntoIter {
        let Self { list, input, name } = self;
        Box::new(list.iter().enumerate().filter_map(move |(index, tag)| {
            let path = format!("{}[{index}]", input.field_path(name));
            if let Tag::Compound(child) = tag {
                Some(input.child_with_path(child, path))
            } else {
                input.report(
                    &path,
                    format!("expected compound, found NBT type {}", tag.id()),
                );
                None
            }
        }))
    }
}

pub struct TypedInputList<'a, T> {
    is_empty: bool,
    values: Box<dyn Iterator<Item = T> + 'a>,
}

impl<T> TypedInputList<'_, T> {
    /// Whether the source list contained any entries, including malformed ones.
    pub fn is_empty(&self) -> bool {
        self.is_empty
    }
}

impl<T> Iterator for TypedInputList<'_, T> {
    type Item = T;
    fn next(&mut self) -> Option<T> {
        self.values.next()
    }
}

fn field_path(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.to_owned()
    } else {
        format!("{path}.{name}")
    }
}

pub trait ValueOutput<C = ()> {
    fn store<T>(&mut self, name: &str, codec: &impl ValueCodec<T, C>, value: &T);
    fn store_nullable<T>(&mut self, name: &str, codec: &impl ValueCodec<T, C>, value: Option<&T>) {
        if let Some(value) = value {
            self.store(name, codec, value);
        }
    }
    fn store_map<T>(&mut self, codec: &impl MapCodec<T, C>, value: &T);
    fn put_boolean(&mut self, name: &str, value: bool) {
        self.put_byte(name, i8::from(value));
    }
    fn put_byte(&mut self, name: &str, value: i8);
    fn put_short(&mut self, name: &str, value: i16);
    fn put_int(&mut self, name: &str, value: i32);
    fn put_long(&mut self, name: &str, value: i64);
    fn put_float(&mut self, name: &str, value: f32);
    fn put_double(&mut self, name: &str, value: f64);
    fn put_string(&mut self, name: &str, value: impl Into<NbtString>);
    fn put_int_array(&mut self, name: &str, value: Vec<i32>);
    fn child(&mut self, name: &str) -> TagValueOutput<'_, C>;
    fn children_list(&mut self, name: &str) -> ValueOutputList<'_, C>;
    fn list<'b, T>(
        &'b mut self,
        name: &str,
        codec: &'b impl ValueCodec<T, C>,
    ) -> TypedOutputList<'b, T, C>;
    fn discard(&mut self, name: &str);
    fn is_empty(&self) -> bool;
}

enum OutputCompound<'a> {
    Owned(Compound),
    Borrowed(&'a mut Compound),
}

pub struct TagValueOutput<'a, C = ()> {
    output: OutputCompound<'a>,
    context: &'a C,
    reporter: Reporter<'a>,
    path: String,
}

impl<'a, C> TagValueOutput<'a, C> {
    pub fn create_with_context(reporter: Reporter<'a>, context: &'a C) -> Self {
        Self {
            output: OutputCompound::Owned(Compound::new()),
            context,
            reporter,
            path: String::new(),
        }
    }
    pub fn build_result(self) -> Compound {
        match self.output {
            OutputCompound::Owned(value) => value,
            OutputCompound::Borrowed(value) => value.clone(),
        }
    }
}

impl<'a> TagValueOutput<'a> {
    pub fn create_without_context(reporter: Reporter<'a>) -> Self {
        Self::create_with_context(reporter, &())
    }
}

impl OutputCompound<'_> {
    fn get(&self) -> &Compound {
        match self {
            Self::Owned(value) => value,
            Self::Borrowed(value) => value,
        }
    }
    fn get_mut(&mut self) -> &mut Compound {
        match self {
            Self::Owned(value) => value,
            Self::Borrowed(value) => value,
        }
    }
    fn insert(&mut self, name: &str, tag: Tag) {
        self.get_mut().insert(name, tag);
    }
}

fn encode_partial<T>(
    reporter: Reporter<'_>,
    path: String,
    result: Result<T, CodecError<T>>,
) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error) => {
            reporter(ValueProblem {
                path,
                message: error.message,
            });
            error.partial
        }
    }
}

fn merge(output: &mut Compound, input: &Compound) {
    for (key, value) in input.iter() {
        if let (Some(Tag::Compound(old)), Tag::Compound(new)) =
            (output.get_mut_utf16(key.as_utf16()), value)
        {
            merge(old, new);
        } else {
            output.insert(key.clone(), value.clone());
        }
    }
}

impl<C> ValueOutput<C> for TagValueOutput<'_, C> {
    fn store<T>(&mut self, name: &str, codec: &impl ValueCodec<T, C>, value: &T) {
        if let Some(tag) = encode_partial(
            self.reporter,
            field_path(&self.path, name),
            codec.encode(value, self.context),
        ) {
            self.output.insert(name, tag);
        }
    }

    fn store_map<T>(&mut self, codec: &impl MapCodec<T, C>, value: &T) {
        if let Some(tag) = encode_partial(
            self.reporter,
            self.path.clone(),
            codec.encode(value, self.context),
        ) {
            merge(self.output.get_mut(), &tag);
        }
    }

    fn put_byte(&mut self, name: &str, value: i8) {
        self.output.insert(name, Tag::Byte(value));
    }
    fn put_short(&mut self, name: &str, value: i16) {
        self.output.insert(name, Tag::Short(value));
    }
    fn put_int(&mut self, name: &str, value: i32) {
        self.output.insert(name, Tag::Int(value));
    }
    fn put_long(&mut self, name: &str, value: i64) {
        self.output.insert(name, Tag::Long(value));
    }
    fn put_float(&mut self, name: &str, value: f32) {
        self.output.insert(name, Tag::Float(value.to_bits()));
    }
    fn put_double(&mut self, name: &str, value: f64) {
        self.output.insert(name, Tag::Double(value.to_bits()));
    }
    fn put_string(&mut self, name: &str, value: impl Into<NbtString>) {
        self.output.insert(name, Tag::String(value.into()));
    }
    fn put_int_array(&mut self, name: &str, value: Vec<i32>) {
        self.output.insert(name, Tag::IntArray(value));
    }

    fn child(&mut self, name: &str) -> TagValueOutput<'_, C> {
        self.output.insert(name, Tag::Compound(Compound::new()));
        let Some(Tag::Compound(child)) = self.output.get_mut().get_mut(name) else {
            unreachable!("inserted compound")
        };
        TagValueOutput {
            output: OutputCompound::Borrowed(child),
            context: self.context,
            reporter: self.reporter,
            path: field_path(&self.path, name),
        }
    }

    fn children_list(&mut self, name: &str) -> ValueOutputList<'_, C> {
        self.output.insert(name, Tag::List(Vec::new()));
        let Some(Tag::List(list)) = self.output.get_mut().get_mut(name) else {
            unreachable!("inserted list")
        };
        ValueOutputList {
            list,
            context: self.context,
            reporter: self.reporter,
            path: field_path(&self.path, name),
        }
    }

    fn list<'b, T>(
        &'b mut self,
        name: &str,
        codec: &'b impl ValueCodec<T, C>,
    ) -> TypedOutputList<'b, T, C> {
        TypedOutputList {
            list: self.children_list(name),
            codec,
        }
    }
    fn discard(&mut self, name: &str) {
        self.output.get_mut().remove(name);
    }
    fn is_empty(&self) -> bool {
        self.output.get().is_empty()
    }
}

pub struct ValueOutputList<'a, C> {
    list: &'a mut Vec<Tag>,
    context: &'a C,
    reporter: Reporter<'a>,
    path: String,
}

impl<C> ValueOutputList<'_, C> {
    pub fn add_child(&mut self) -> TagValueOutput<'_, C> {
        let index = self.list.len();
        self.list.push(Tag::Compound(Compound::new()));
        let Some(Tag::Compound(child)) = self.list.last_mut() else {
            unreachable!("appended compound")
        };
        TagValueOutput {
            output: OutputCompound::Borrowed(child),
            context: self.context,
            reporter: self.reporter,
            path: format!("{}[{index}]", self.path),
        }
    }
    pub fn discard_last(&mut self) {
        self.list.pop();
    }
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
}

pub struct TypedOutputList<'a, T, C> {
    list: ValueOutputList<'a, C>,
    codec: &'a dyn ValueCodec<T, C>,
}

impl<T, C> TypedOutputList<'_, T, C> {
    pub fn add(&mut self, value: &T) {
        let path = format!("{}[{}]", self.list.path, self.list.list.len());
        if let Some(tag) = encode_partial(
            self.list.reporter,
            path,
            self.codec.encode(value, self.list.context),
        ) {
            self.list.list.push(tag);
        }
    }
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
}
