//! Canvas's Gson summary field names, units, and numeric spelling.
use super::super::results::java_hash;
use super::Percentiles;
use super::parse::JfrStatsResult;
use super::stats::*;

type Fields = Vec<(String, Json)>;

enum Json {
    Object(Fields),
    Array(Vec<Self>),
    String(String),
    Token(String),
}

impl From<&str> for Json {
    fn from(value: &str) -> Self {
        Self::String(value.to_owned())
    }
}

impl From<String> for Json {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

macro_rules! token {
    ($($ty:ty),+) => {
        $(impl From<$ty> for Json {
            fn from(value: $ty) -> Self { Self::Token(value.to_string()) }
        })+
    };
}
token!(i32, i64, usize, bool);

impl From<f64> for Json {
    fn from(value: f64) -> Self {
        Self::Token(float_token(value, value.to_string(), format!("{value:e}")))
    }
}

impl From<f32> for Json {
    fn from(value: f32) -> Self {
        Self::Token(float_token(
            f64::from(value),
            value.to_string(),
            format!("{value:e}"),
        ))
    }
}

pub(crate) fn float_token(value: f64, plain: String, scientific: String) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value == f64::INFINITY {
        return "Infinity".to_owned();
    }
    if value == f64::NEG_INFINITY {
        return "-Infinity".to_owned();
    }
    if value == 0.0 || (0.001..10_000_000.0).contains(&value.abs()) {
        return if plain.contains('.') {
            plain
        } else {
            format!("{plain}.0")
        };
    }
    let (mantissa, exponent) = scientific.split_once('e').unwrap();
    if mantissa.contains('.') {
        format!("{mantissa}E{exponent}")
    } else {
        format!("{value:.1e}").replace('e', "E")
    }
}

fn append_string(out: &mut String, value: &str) {
    for c in serde_json::to_string(value).unwrap().chars() {
        match c {
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '=' => out.push_str("\\u003d"),
            '&' => out.push_str("\\u0026"),
            '\'' => out.push_str("\\u0027"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            _ => out.push(c),
        }
    }
}

impl Json {
    fn write(&self, out: &mut String, depth: usize) {
        match self {
            Self::String(value) => append_string(out, value),
            Self::Token(value) => out.push_str(value),
            Self::Array(values) => {
                collection(out, depth, '[', ']', values.iter(), |out, depth, value| {
                    value.write(out, depth)
                })
            }
            Self::Object(fields) => collection(
                out,
                depth,
                '{',
                '}',
                fields.iter(),
                |out, depth, (key, value)| {
                    append_string(out, key);
                    out.push_str(": ");
                    value.write(out, depth);
                },
            ),
        }
    }
}

fn collection<T>(
    out: &mut String,
    depth: usize,
    opening: char,
    closing: char,
    values: impl ExactSizeIterator<Item = T>,
    write: impl Fn(&mut String, usize, T),
) {
    out.push(opening);
    let len = values.len();
    for (index, value) in values.enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push('\n');
        out.push_str(&"  ".repeat(depth + 1));
        write(out, depth + 1, value);
    }
    if len > 0 {
        out.push('\n');
        out.push_str(&"  ".repeat(depth));
    }
    out.push(closing);
}

macro_rules! fields {
    ($($key:expr => $value:expr),* $(,)?) => {
        vec![$(($key.to_owned(), Json::from($value))),*]
    };
}

macro_rules! object {
    ($($key:expr => $value:expr),* $(,)?) => {
        Json::Object(fields![$($key => $value),*])
    };
}

pub struct JfrResultJsonSerializer;

impl JfrResultJsonSerializer {
    pub fn format(stats: &JfrStatsResult) -> String {
        let mut root = fields![
            "startedEpoch" => stats.recording_started_nanos.div_euclid(1_000_000),
            "endedEpoch" => stats.recording_ended_nanos.div_euclid(1_000_000),
            "durationMs" => stats.recording_duration_nanos / 1_000_000,
        ];
        if let Some(duration) = stats.world_creation_duration_nanos {
            root.push(("worldGenDurationMs".into(), (duration / 1_000_000).into()));
        }
        let heap = &stats.heap_summary;
        root.extend(fields![
            "heap" => object![
                "allocationRateBytesPerSecond" => heap.allocation_rate_bytes_per_second,
                "gcCount" => heap.total_gcs,
                "gcOverHeadPercent" => heap.gc_overhead(),
                "gcTotalDurationMs" => heap.gc_total_duration_nanos / 1_000_000,
            ],
            "cpuPercent" => object![
                "jvm" => cpu(stats, |s| s.jvm),
                "userJvm" => cpu(stats, |s| s.user_jvm),
                "system" => cpu(stats, |s| s.system),
            ],
            "network" => object![
                "sent" => io_summary(&stats.sent_packets_summary, packet),
                "received" => io_summary(&stats.received_packets_summary, packet),
            ],
            "fileIO" => object![
                "write" => file_io(&stats.file_writes),
                "read" => file_io(&stats.file_reads),
                "chunksRead" => io_summary(&stats.read_chunks, chunk),
                "chunksWritten" => io_summary(&stats.written_chunks, chunk),
            ],
        ]);
        if !stats.fps.is_empty() {
            let fps: Vec<_> = stats.fps.iter().map(|stat| stat.fps).collect();
            let average = fps.iter().map(|v| i64::from(*v)).sum::<i64>() as f64 / fps.len() as f64;
            let mut fields = fields![
                "minFps" => *fps.iter().min().unwrap(),
                "averageFps" => average,
                "maxFps" => *fps.iter().max().unwrap(),
            ];
            fields.extend(percentiles(Percentiles::evaluate_i32(&fps)));
            root.push(("fps".into(), Json::Object(fields)));
        }
        if !stats.server_tick_times.is_empty() {
            let ticks: Vec<_> = stats
                .server_tick_times
                .iter()
                .map(|stat| stat.current_average_nanos as f64 / 1_000_000.0)
                .collect();
            let (min, average, max) = distribution(&ticks);
            let mut fields = fields!["minMs" => min, "averageMs" => average, "maxMs" => max];
            fields.extend(percentiles(Percentiles::evaluate(&ticks)));
            root.push(("serverTick".into(), Json::Object(fields)));
        }
        root.extend(fields![
            "threadAllocation" => Json::Array(stats.thread_allocation_summary.allocations_per_second_by_thread.iter()
                .map(|(name, bytes)| object!["thread" => name.as_str(), "bytesPerSecond" => *bytes]).collect()),
            "chunkGen" => chunk_gen(stats),
            "structureGen" => structure_gen(&stats.structure_gen_stats),
        ]);
        let mut out = String::new();
        Json::Object(root).write(&mut out, 0);
        out
    }
}

fn percentiles(values: impl IntoIterator<Item = (u8, f64)>) -> Fields {
    values
        .into_iter()
        .map(|(key, value)| (format!("p{key}"), value.into()))
        .collect()
}

fn distribution(values: &[f64]) -> (f64, f64, f64) {
    let (mut sum, mut correction, mut simple_sum) = (0.0, 0.0, 0.0);
    let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
    for &value in values {
        simple_sum += value;
        let corrected = value - correction;
        let next = sum + corrected;
        correction = (next - sum) - corrected;
        sum = next;
        if value.is_nan() || min.is_nan() {
            min = f64::NAN;
        } else {
            min = if min.total_cmp(&value).is_gt() {
                value
            } else {
                min
            };
        }
        if value.is_nan() || max.is_nan() {
            max = f64::NAN;
        } else {
            max = if max.total_cmp(&value).is_lt() {
                value
            } else {
                max
            };
        }
    }
    let total = sum - correction;
    let total = if total.is_nan() && simple_sum.is_infinite() {
        simple_sum
    } else {
        total
    };
    (
        min,
        if values.is_empty() {
            0.0
        } else {
            total / values.len() as f64
        },
        max,
    )
}

fn cpu(stats: &JfrStatsResult, field: impl Fn(&CpuLoadStat) -> f64) -> Json {
    let values: Vec<_> = stats.cpu_load_stats.iter().map(field).collect();
    let (min, average, max) = distribution(&values);
    object!["min" => min, "average" => average, "max" => max]
}

fn packet(id: &PacketIdentification) -> Fields {
    fields!["protocolId" => id.protocol_id.as_str(), "packetId" => id.packet_id.as_str()]
}

fn chunk(id: &ChunkIdentification) -> Fields {
    fields!["level" => id.level.as_str(), "dimension" => id.dimension.as_str(), "x" => id.x, "z" => id.z]
}

fn io_summary<T>(summary: &IoSummary<T>, identifier: impl Fn(&T) -> Fields) -> Json {
    let contributors = summary.largest_size_contributors.iter().map(|(id, count)| {
        let mut fields = identifier(id);
        fields.extend(fields!["totalBytes" => count.total_size, "count" => count.total_count, "averageSize" => count.average_size()]);
        Json::Object(fields)
    }).collect();
    object![
        "totalBytes" => summary.total.total_size,
        "count" => summary.total.total_count,
        "bytesPerSecond" => summary.size_per_second(),
        "countPerSecond" => summary.counts_per_second(),
        "topContributors" => Json::Array(contributors),
    ]
}

fn file_io(summary: &FileIOSummary) -> Json {
    object![
        "totalBytes" => summary.total_bytes,
        "count" => summary.counts,
        "bytesPerSecond" => summary.bytes_per_second,
        "countPerSecond" => summary.counts_per_second,
        "topContributors" => Json::Array(summary.top_ten_contributors_by_total_bytes.iter().map(|(path, bytes)| {
            object!["path" => path.as_str(), "totalBytes" => *bytes]
        }).collect()),
    ]
}

fn timed_fields<T>(summary: &TimedStatSummary<'_, T>) -> Fields {
    fields![
        "count" => summary.count,
        "durationNanosTotal" => summary.total_duration_nanos,
        "durationNanosAvg" => summary.total_duration_nanos / summary.count as i64,
        "durationNanosPercentiles" => Json::Object(percentiles(summary.percentiles_nanos.iter().copied())),
    ]
}

fn extremes<T>(summary: &TimedStatSummary<'_, T>, encode: impl Fn(&T) -> Json) -> Fields {
    let mut fields =
        fields!["fastest" => encode(summary.fastest), "slowest" => encode(summary.slowest)];
    if let Some(second) = summary.second_slowest {
        fields.push(("secondSlowest".into(), encode(second)));
    }
    fields
}

fn chunk_gen(stats: &JfrStatsResult) -> Json {
    let summaries = stats.chunk_gen_summary();
    if summaries.is_empty() {
        return Json::Object(Vec::new());
    }
    let total = summaries
        .iter()
        .map(|(_, stat)| stat.total_duration_nanos as f64)
        .sum::<f64>();
    let summaries = summaries
        .into_iter()
        .map(|(name, summary)| {
            let mut fields = fields!["state" => name];
            fields.extend(timed_fields(&summary));
            fields.extend(extremes(&summary, |stat| {
                object![
                    "durationNanos" => stat.duration_nanos,
                    "level" => stat.level.as_str(),
                    "chunkPosX" => stat.chunk_pos.0,
                    "chunkPosZ" => stat.chunk_pos.1,
                    "worldPosX" => stat.world_pos.0,
                    "worldPosZ" => stat.world_pos.1,
                ]
            }));
            Json::Object(fields)
        })
        .collect();
    object!["durationNanosTotal" => total, "status" => Json::Array(summaries)]
}

fn structure_gen(stats: &[StructureGenStat]) -> Json {
    let Some(summary) = TimedStatSummary::summary(stats) else {
        return Json::Object(Vec::new());
    };
    let mut by_name = SummaryGroups::<&str, Vec<_>>::new();
    for stat in stats {
        by_name.get_or_insert(&stat.structure_name).push(stat);
    }
    let groups = by_name
        .into_java_order(|name| java_hash(name))
        .map(|(name, stats)| {
            let mut fields = fields!["name" => name];
            fields.extend(timed_fields(&TimedStatSummary::summary(stats).unwrap()));
            Json::Object(fields)
        })
        .collect();
    let mut fields = fields!["structure" => Json::Array(groups)];
    fields.extend(extremes(&summary, |stat| {
        object![
            "durationNanos" => stat.duration_nanos,
            "chunkPosX" => stat.chunk_pos.0,
            "chunkPosZ" => stat.chunk_pos.1,
            "structureName" => stat.structure_name.as_str(),
            "level" => stat.level.as_str(),
            "success" => stat.success,
        ]
    }));
    Json::Object(fields)
}
