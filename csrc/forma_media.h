/*
 * Forma C17 Static FFmpeg 7.1 LTS Media Engine Public ABI
 *
 * Thread-safety:
 *   All entry points are re-entrant and safe to invoke concurrently from
 *   multiple threads. No mutable non-const global state is retained across
 *   calls; diagnostics are written into the caller-provided error buffer.
 *
 * String encoding:
 *   All file paths and option strings are UTF-8 NUL-terminated C strings.
 *   On Windows, FFmpeg's file protocol decodes UTF-8 paths to UTF-16LE
 *   internally when calling Win32 APIs.
 */

#ifndef FORMA_MEDIA_H
#define FORMA_MEDIA_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes returned by forma_media_* entry points */
#define FORMA_OK                 0
#define FORMA_ERR_INVALID_ARG   -1
#define FORMA_ERR_CANCELLED     -2
#define FORMA_ERR_IO            -3
#define FORMA_ERR_NO_STREAM     -4
#define FORMA_ERR_UNSUPPORTED   -5
#define FORMA_ERR_FFMPEG        -6
#define FORMA_ERR_OOM           -7

/* Buffer sizing constants */
#define FORMA_ERR_BUF_SIZE      512
#define FORMA_CODEC_NAME_LEN    64
#define FORMA_PIX_FMT_NAME_LEN  32

/*
 * Key/value string pair forwarded to FFmpeg AVDictionary options
 * (e.g. preset="veryfast", crf="23", quality="75", movflags="+faststart", loop="0").
 */
typedef struct FormaKvOption {
    const char *key;
    const char *value;
} FormaKvOption;

/*
 * Cooperative cancellation callback.
 * Return non-zero to request immediate cancellation, 0 to continue.
 * Invoked from FFmpeg's AVIO interrupt callback and per-packet/frame loops.
 */
typedef int (*FormaCancelCallback)(void *user_data);

/*
 * Progress callback.
 *   progress:      normalized progress in [0.0f, 0.99f] when duration is known,
 *                  or < 0.0f when progress is indeterminate.
 *   out_time_secs: current processed output media timestamp in seconds (>= 0.0).
 *   user_data:     caller-supplied opaque pointer from the spec struct.
 */
typedef void (*FormaProgressCallback)(float progress, double out_time_secs, void *user_data);

/*
 * Media metadata returned by forma_media_probe().
 * Display dimensions (width, height) already reflect any 90/270 degree
 * display-matrix rotation on the primary video stream.
 */
typedef struct FormaProbeResult {
    double duration_secs;                       /* > 0.0 when known, 0.0 if unavailable */
    uint32_t width;                             /* Primary video display width (0 if no video) */
    uint32_t height;                            /* Primary video display height (0 if no video) */
    int32_t rotation_degrees;                   /* Clockwise display rotation: 0, 90, 180, or 270 */
    int32_t has_video;                          /* Non-zero if a non-attached-pic video stream exists */
    int32_t has_audio;                          /* Non-zero if an audio stream exists */
    int32_t audio_sample_rate;                  /* Primary audio sample rate in Hz (0 if no audio) */
    int32_t audio_channels;                     /* Primary audio channel count (0 if no audio) */
    double video_fps;                           /* Primary video frame rate in fps (0.0 if unknown) */
    char format_name[FORMA_CODEC_NAME_LEN];     /* Detected container demuxer name (UTF-8) */
    char video_codec[FORMA_CODEC_NAME_LEN];     /* Primary video codec name (UTF-8, "" if none) */
    char audio_codec[FORMA_CODEC_NAME_LEN];     /* Primary audio codec name (UTF-8, "" if none) */
    char video_pix_fmt[FORMA_PIX_FMT_NAME_LEN]; /* Primary video pixel format (UTF-8, "" if none) */
} FormaProbeResult;

/*
 * Lossless stream-copy trim specification for forma_media_remux_trim().
 */
typedef struct FormaRemuxSpec {
    const char *input_path;             /* UTF-8 input path (required) */
    const char *output_path;            /* UTF-8 output path (required) */
    const char *output_format_name;     /* Optional muxer short name; NULL guesses from output_path */
    double start_secs;                  /* <= 0.0 starts at beginning */
    double duration_secs;               /* <= 0.0 copies through EOF */
    int32_t include_audio;              /* Non-zero copies primary audio stream if present; 0 drops audio */
    int32_t faststart;                  /* Non-zero sets movflags=+faststart for mp4/mov containers */
    const FormaKvOption *muxer_opts;    /* Optional extra muxer options (may be NULL if count == 0) */
    size_t muxer_opt_count;
    double expected_duration_secs;      /* Optional expected output duration for progress; <= 0.0 auto */
    FormaProgressCallback progress_cb;  /* Optional */
    FormaCancelCallback cancel_cb;      /* Optional */
    void *user_data;                    /* Opaque pointer passed to callbacks */
} FormaRemuxSpec;

/*
 * Unified transcoding specification for forma_media_transcode().
 * Supports all 17 Forma output modes:
 *   - Image -> Image (single frame via max_video_frames = 1, audio_codec = NULL)
 *   - Video -> Video (video_codec + optional audio_codec, trim, vf/af filtergraphs)
 *   - Video -> Animated GIF (palettegen/paletteuse DAG in video_filtergraph, loop=0)
 *   - Video/Audio -> Audio (video_codec = NULL, audio_codec set, audio_optional = 0)
 */
typedef struct FormaTranscodeSpec {
    const char *input_path;             /* UTF-8 input path (required) */
    const char *output_path;            /* UTF-8 output path (required) */
    const char *output_format_name;     /* Optional muxer short name (e.g. "ipod"); NULL guesses from output_path */

    /* Input trimming (<= 0.0 disables start seek or duration cutoff) */
    double start_secs;
    double duration_secs;

    /* Video stream settings (video_codec == NULL or "" drops video) */
    const char *video_codec;            /* FFmpeg encoder name (e.g. "libx264", "libvpx-vp9", "mjpeg", "gif") */
    const char *video_pix_fmt;          /* Optional forced output pixel format (e.g. "yuv420p"); NULL auto-negotiates */
    const char *video_filtergraph;      /* Optional avfilter graph string (simple chain or split/palette DAG) */
    int64_t video_bitrate;              /* < 0 codec default; 0 explicit zero (for libvpx-vp9 CRF); > 0 bps */
    double video_qscale;                /* <= 0.0 disabled; > 0.0 enables AV_CODEC_FLAG_QSCALE (q * FF_QP2LAMBDA) */
    int64_t max_video_frames;           /* <= 0 unlimited; > 0 caps encoded video frames (use 1 for still images) */
    int32_t disable_autorotate;         /* 0 auto-applies input displaymatrix rotation; non-zero disables */
    const FormaKvOption *video_opts;    /* Optional video encoder options (e.g. preset, crf, quality) */
    size_t video_opt_count;

    /* Audio stream settings (audio_codec == NULL or "" drops audio) */
    const char *audio_codec;            /* FFmpeg encoder name (e.g. "aac", "libopus", "libmp3lame", "libvorbis") */
    const char *audio_filtergraph;      /* Optional avfilter audio graph string (e.g. "volume=1.50,atempo=1.5") */
    int64_t audio_bitrate;              /* < 0 codec default; >= 0 bps */
    double audio_qscale;                /* <= 0.0 disabled; > 0.0 enables AV_CODEC_FLAG_QSCALE (q * FF_QP2LAMBDA) */
    int32_t audio_optional;             /* Non-zero tolerates missing input audio (-map 0:a?); 0 requires audio */
    const FormaKvOption *audio_opts;    /* Optional audio encoder options */
    size_t audio_opt_count;

    /* Container muxer options (e.g. movflags=+faststart, loop=0) */
    const FormaKvOption *muxer_opts;
    size_t muxer_opt_count;

    /* Progress & cancellation */
    double expected_duration_secs;      /* Optional expected output duration for progress; <= 0.0 auto */
    int32_t track_progress;             /* Non-zero enables progress_cb updates; 0 suppresses them */
    FormaProgressCallback progress_cb;  /* Optional */
    FormaCancelCallback cancel_cb;      /* Optional */
    void *user_data;                    /* Opaque pointer passed to callbacks */
} FormaTranscodeSpec;

/*
 * Return static FFmpeg build version string (from av_version_info()).
 */
const char *forma_media_ffmpeg_version(void);

/*
 * Inspect media file metadata without decoding full streams.
 * Populates *out_result on FORMA_OK.
 */
int32_t forma_media_probe(
    const char *input_path,
    FormaProbeResult *out_result,
    char *err_buf,
    size_t err_buf_len
);

/*
 * Extract a single preview frame at seek_secs (with EOF/short-clip fallback),
 * auto-applying display-matrix rotation and scaling + letterboxing/pillarboxing
 * on a #1E1E1E background into tightly packed RGBA bytes (width * height * 4).
 */
int32_t forma_media_thumbnail(
    const char *input_path,
    double seek_secs,
    uint32_t width,
    uint32_t height,
    uint8_t *out_rgba,
    size_t out_rgba_len,
    char *err_buf,
    size_t err_buf_len
);

/*
 * Losslessly remux and optionally trim primary video + optional audio streams.
 * Rebases timestamps from zero, supports movflags=+faststart, and applies
 * aac_adtstoasc bitstream filtering when remuxing raw ADTS AAC into MP4/MOV/MKV.
 */
int32_t forma_media_remux_trim(
    const FormaRemuxSpec *spec,
    char *err_buf,
    size_t err_buf_len
);

/*
 * Transcode media according to *spec across image, video, animated GIF, and
 * audio workflows with optional trim, filtergraphs, progress, and cancellation.
 */
int32_t forma_media_transcode(
    const FormaTranscodeSpec *spec,
    char *err_buf,
    size_t err_buf_len
);

#ifdef __cplusplus
}
#endif

#endif /* FORMA_MEDIA_H */
