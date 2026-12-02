/*
 * Forma C17 Static FFmpeg 7.1 LTS Media Engine Implementation
 *
 * Implements the four core in-process media primitives declared in forma_media.h:
 *   1. forma_media_probe      - container/stream metadata inspection with display rotation
 *   2. forma_media_thumbnail  - seek + EOF fallback + autorotate + letterbox RGBA preview
 *   3. forma_media_remux_trim - lossless stream-copy trim with PTS/DTS rebase & faststart
 *   4. forma_media_transcode  - unified image, video, animated GIF, and audio transcoding
 *
 * Strict C17, thread-safe (zero mutable non-const global state beyond one-time
 * av_log_set_level initialization), FFmpeg 7.1 API only, MSVC/Clang/GCC clean.
 */

#include "forma_media.h"

#include <ctype.h>
#include <errno.h>
#include <limits.h>
#include <math.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#else
#include <pthread.h>
#endif

#include <libavcodec/avcodec.h>
#include <libavcodec/bsf.h>
#include <libavfilter/avfilter.h>
#include <libavfilter/buffersink.h>
#include <libavfilter/buffersrc.h>
#include <libavformat/avformat.h>
#include <libavformat/avio.h>
#include <libavutil/avutil.h>
#include <libavutil/channel_layout.h>
#include <libavutil/dict.h>
#include <libavutil/display.h>
#include <libavutil/error.h>
#include <libavutil/frame.h>
#include <libavutil/mathematics.h>
#include <libavutil/mem.h>
#include <libavutil/opt.h>
#include <libavutil/pixdesc.h>
#include <libavutil/pixfmt.h>
#include <libavutil/rational.h>
#include <libavutil/samplefmt.h>

/* =========================================================================
 * One-time thread-safe FFmpeg log level initialization
 * ========================================================================= */

#ifdef _WIN32
static INIT_ONCE g_forma_log_once = INIT_ONCE_STATIC_INIT;

static BOOL CALLBACK forma_log_init_cb(PINIT_ONCE once, PVOID param, PVOID *ctx) {
    (void)once;
    (void)param;
    (void)ctx;
    av_log_set_level(AV_LOG_QUIET);
    return TRUE;
}

static void forma_init_logging_once(void) {
    InitOnceExecuteOnce(&g_forma_log_once, forma_log_init_cb, NULL, NULL);
}
#else
static pthread_once_t g_forma_log_once = PTHREAD_ONCE_INIT;

static void forma_log_init_cb(void) {
    av_log_set_level(AV_LOG_QUIET);
}

static void forma_init_logging_once(void) {
    pthread_once(&g_forma_log_once, forma_log_init_cb);
}
#endif

/* =========================================================================
 * String, error, option, and callback utilities
 * ========================================================================= */

static void forma_clear_err(char *err_buf, size_t err_buf_len) {
    if (err_buf && err_buf_len > 0) {
        err_buf[0] = '\0';
    }
}

static void forma_copy_str(char *dst, size_t dst_size, const char *src) {
    if (!dst || dst_size == 0) {
        return;
    }
    if (!src) {
        dst[0] = '\0';
        return;
    }
    size_t len = strlen(src);
    if (len >= dst_size) {
        len = dst_size - 1;
    }
    if (len > 0) {
        memcpy(dst, src, len);
    }
    dst[len] = '\0';
}

static int forma_str_ieq(const char *a, const char *b) {
    if (!a || !b) {
        return 0;
    }
    while (*a && *b) {
        int ca = tolower((unsigned char)*a);
        int cb = tolower((unsigned char)*b);
        if (ca != cb) {
            return 0;
        }
        a++;
        b++;
    }
    return *a == '\0' && *b == '\0';
}

static int forma_str_has_token_ci(const char *csv, const char *token) {
    if (!csv || !token || token[0] == '\0') {
        return 0;
    }
    size_t tok_len = strlen(token);
    const char *p = csv;
    while (*p) {
        const char *comma = strchr(p, ',');
        size_t seg_len = comma ? (size_t)(comma - p) : strlen(p);
        if (seg_len == tok_len) {
            int match = 1;
            for (size_t i = 0; i < tok_len; i++) {
                if (tolower((unsigned char)p[i]) != tolower((unsigned char)token[i])) {
                    match = 0;
                    break;
                }
            }
            if (match) {
                return 1;
            }
        }
        if (!comma) {
            break;
        }
        p = comma + 1;
    }
    return 0;
}

static int forma_is_mov_family(const char *format_name) {
    return forma_str_has_token_ci(format_name, "mp4") ||
           forma_str_has_token_ci(format_name, "mov") ||
           forma_str_has_token_ci(format_name, "ipod");
}

static void forma_set_err(char *err_buf, size_t err_buf_len, const char *fmt, ...) {
    if (!err_buf || err_buf_len == 0 || !fmt) {
        return;
    }
    va_list ap;
    va_start(ap, fmt);
    int written = vsnprintf(err_buf, err_buf_len, fmt, ap);
    va_end(ap);
    if (written < 0) {
        err_buf[0] = '\0';
    } else {
        err_buf[err_buf_len - 1] = '\0';
    }
}

static void forma_set_av_err(char *err_buf, size_t err_buf_len, const char *context, int av_err) {
    char av_msg[AV_ERROR_MAX_STRING_SIZE];
    av_msg[0] = '\0';
    av_strerror(av_err, av_msg, sizeof(av_msg));
    if (context && context[0] != '\0') {
        forma_set_err(err_buf, err_buf_len, "%s: %s", context, av_msg);
    } else {
        forma_copy_str(err_buf, err_buf_len, av_msg);
    }
}

static int32_t forma_map_av_err(int av_err, int was_cancelled) {
    if (was_cancelled || av_err == AVERROR_EXIT) {
        return FORMA_ERR_CANCELLED;
    }
    if (av_err == AVERROR(ENOMEM)) {
        return FORMA_ERR_OOM;
    }
    if (av_err == AVERROR(ENOENT) || av_err == AVERROR(EACCES) ||
        av_err == AVERROR(EIO) || av_err == AVERROR(ENOSPC)) {
        return FORMA_ERR_IO;
    }
    return FORMA_ERR_FFMPEG;
}

static int forma_dict_from_kv(
    AVDictionary **dict,
    const FormaKvOption *opts,
    size_t count,
    char *err_buf,
    size_t err_buf_len
) {
    if (!opts || count == 0) {
        return 0;
    }
    for (size_t i = 0; i < count; i++) {
        if (!opts[i].key || opts[i].key[0] == '\0' || !opts[i].value) {
            forma_set_err(err_buf, err_buf_len, "option entry %zu has NULL/empty key or value", i);
            return AVERROR(EINVAL);
        }
        int ret = av_dict_set(dict, opts[i].key, opts[i].value, 0);
        if (ret < 0) {
            forma_set_av_err(err_buf, err_buf_len, "failed to set FFmpeg option", ret);
            return ret;
        }
    }
    return 0;
}

typedef struct FormaInterruptState {
    FormaCancelCallback cancel_cb;
    void *user_data;
    int cancelled;
} FormaInterruptState;

static int forma_interrupt_cb(void *opaque) {
    FormaInterruptState *st = (FormaInterruptState *)opaque;
    if (!st || !st->cancel_cb) {
        return 0;
    }
    if (st->cancelled) {
        return 1;
    }
    if (st->cancel_cb(st->user_data) != 0) {
        st->cancelled = 1;
        return 1;
    }
    return 0;
}

static int forma_is_cancelled(FormaInterruptState *st) {
    return forma_interrupt_cb(st) != 0;
}

static void forma_emit_progress(
    FormaProgressCallback cb,
    void *user_data,
    int enabled,
    double total_duration_secs,
    double out_time_secs,
    float max_cap,
    float *last_progress
) {
    if (!cb || !enabled) {
        return;
    }
    double safe_time = (isfinite(out_time_secs) && out_time_secs > 0.0) ? out_time_secs : 0.0;
    if (!isfinite(total_duration_secs) || total_duration_secs <= 0.0) {
        if (*last_progress < 0.0f) {
            return;
        }
        *last_progress = -1.0f;
        cb(-1.0f, safe_time, user_data);
        return;
    }

    double ratio_d = safe_time / total_duration_secs;
    if (ratio_d < 0.0) {
        ratio_d = 0.0;
    }
    if (ratio_d > (double)max_cap) {
        ratio_d = (double)max_cap;
    }
    float ratio = (float)ratio_d;
    if (ratio > *last_progress + 0.0005f || (*last_progress <= 0.0f && ratio > 0.0f)) {
        *last_progress = ratio;
        cb(ratio, safe_time, user_data);
    }
}

/* =========================================================================
 * Stream selection, duration extraction, and display-matrix rotation helpers
 * ========================================================================= */

static int forma_find_primary_video_stream(const AVFormatContext *fmt_ctx) {
    int first_valid = -1;
    for (unsigned int i = 0; i < fmt_ctx->nb_streams; i++) {
        const AVStream *st = fmt_ctx->streams[i];
        if (!st || !st->codecpar) {
            continue;
        }
        if (st->codecpar->codec_type != AVMEDIA_TYPE_VIDEO) {
            continue;
        }
        if ((st->disposition & AV_DISPOSITION_ATTACHED_PIC) != 0) {
            continue;
        }
        if ((st->disposition & AV_DISPOSITION_DEFAULT) != 0) {
            return (int)i;
        }
        if (first_valid < 0) {
            first_valid = (int)i;
        }
    }
    return first_valid;
}

static int forma_find_primary_audio_stream(const AVFormatContext *fmt_ctx) {
    int first_valid = -1;
    for (unsigned int i = 0; i < fmt_ctx->nb_streams; i++) {
        const AVStream *st = fmt_ctx->streams[i];
        if (!st || !st->codecpar) {
            continue;
        }
        if (st->codecpar->codec_type != AVMEDIA_TYPE_AUDIO) {
            continue;
        }
        if ((st->disposition & AV_DISPOSITION_DEFAULT) != 0) {
            return (int)i;
        }
        if (first_valid < 0) {
            first_valid = (int)i;
        }
    }
    return first_valid;
}

static double forma_parse_duration_tag(const AVDictionary *metadata) {
    if (!metadata) {
        return 0.0;
    }
    const AVDictionaryEntry *entry = av_dict_get(metadata, "DURATION", NULL, AV_DICT_IGNORE_SUFFIX);
    if (!entry || !entry->value) {
        return 0.0;
    }
    const char *p = entry->value;
    char *end1 = NULL;
    unsigned long hh = strtoul(p, &end1, 10);
    if (end1 == p || *end1 != ':') {
        return 0.0;
    }
    char *end2 = NULL;
    unsigned long mm = strtoul(end1 + 1, &end2, 10);
    if (end2 == end1 + 1 || *end2 != ':') {
        return 0.0;
    }
    char *end3 = NULL;
    double ss = strtod(end2 + 1, &end3);
    if (end3 == end2 + 1 || !isfinite(ss) || ss < 0.0) {
        return 0.0;
    }
    double total = (double)hh * 3600.0 + (double)mm * 60.0 + ss;
    return (isfinite(total) && total > 0.0) ? total : 0.0;
}

static double forma_stream_duration_secs(const AVStream *st) {
    if (!st) {
        return 0.0;
    }
    if (st->duration != AV_NOPTS_VALUE && st->duration > 0 &&
        st->time_base.num > 0 && st->time_base.den > 0) {
        double secs = (double)st->duration * av_q2d(st->time_base);
        if (isfinite(secs) && secs > 0.0) {
            return secs;
        }
    }
    return forma_parse_duration_tag(st->metadata);
}

static double forma_extract_duration_secs(
    const AVFormatContext *fmt_ctx,
    int video_idx,
    int audio_idx
) {
    if (fmt_ctx->duration != AV_NOPTS_VALUE && fmt_ctx->duration > 0) {
        double secs = (double)fmt_ctx->duration / (double)AV_TIME_BASE;
        if (isfinite(secs) && secs > 0.0) {
            return secs;
        }
    }
    if (video_idx >= 0 && (unsigned int)video_idx < fmt_ctx->nb_streams) {
        double secs = forma_stream_duration_secs(fmt_ctx->streams[video_idx]);
        if (secs > 0.0) {
            return secs;
        }
    }
    if (audio_idx >= 0 && (unsigned int)audio_idx < fmt_ctx->nb_streams) {
        double secs = forma_stream_duration_secs(fmt_ctx->streams[audio_idx]);
        if (secs > 0.0) {
            return secs;
        }
    }
    for (unsigned int i = 0; i < fmt_ctx->nb_streams; i++) {
        double secs = forma_stream_duration_secs(fmt_ctx->streams[i]);
        if (secs > 0.0) {
            return secs;
        }
    }
    return 0.0;
}

static int32_t forma_snap_quadrant_degrees(double cw_degrees) {
    if (!isfinite(cw_degrees)) {
        return 0;
    }
    long long rounded = llround(cw_degrees);
    int norm = (int)(((rounded % 360) + 360) % 360);
    if (norm >= 45 && norm < 135) {
        return 90;
    }
    if (norm >= 135 && norm < 225) {
        return 180;
    }
    if (norm >= 225 && norm < 315) {
        return 270;
    }
    return 0;
}

static void forma_get_stream_transform(
    const AVStream *st,
    const AVFrame *frame,
    int32_t *out_cw_degrees,
    int *out_hflip
) {
    *out_cw_degrees = 0;
    *out_hflip = 0;

    const uint8_t *matrix_bytes = NULL;
    if (st && st->codecpar && st->codecpar->coded_side_data &&
        st->codecpar->nb_coded_side_data > 0) {
        const AVPacketSideData *sd = av_packet_side_data_get(
            st->codecpar->coded_side_data,
            st->codecpar->nb_coded_side_data,
            AV_PKT_DATA_DISPLAYMATRIX
        );
        if (sd && sd->data && sd->size >= 9 * sizeof(int32_t)) {
            matrix_bytes = sd->data;
        }
    }
    if (!matrix_bytes && frame) {
        const AVFrameSideData *fsd = av_frame_get_side_data(frame, AV_FRAME_DATA_DISPLAYMATRIX);
        if (fsd && fsd->data && fsd->size >= 9 * sizeof(int32_t)) {
            matrix_bytes = fsd->data;
        }
    }

    if (matrix_bytes) {
        int32_t m[9];
        memcpy(m, matrix_bytes, sizeof(m));
        int64_t det = (int64_t)m[0] * (int64_t)m[4] - (int64_t)m[1] * (int64_t)m[3];
        if (det < 0) {
            *out_hflip = 1;
            m[0] = -m[0];
            m[3] = -m[3];
        }
        /* av_display_rotation_get returns CCW angle in [-180, 180]; negate for CW display angle. */
        double ccw = av_display_rotation_get(m);
        if (isfinite(ccw)) {
            *out_cw_degrees = forma_snap_quadrant_degrees(-ccw);
            return;
        }
    }

    if (st && st->metadata) {
        const AVDictionaryEntry *rot = av_dict_get(st->metadata, "rotate", NULL, 0);
        if (rot && rot->value) {
            char *endp = NULL;
            double deg = strtod(rot->value, &endp);
            if (endp != rot->value && isfinite(deg)) {
                *out_cw_degrees = forma_snap_quadrant_degrees(deg);
            }
        }
    }
}

static const char *forma_autorotate_filter_str(int32_t cw_deg, int hflip) {
    if (!hflip) {
        switch (cw_deg) {
            case 90:  return "transpose=1";
            case 180: return "hflip,vflip";
            case 270: return "transpose=2";
            default:  return NULL;
        }
    } else {
        switch (cw_deg) {
            case 90:  return "hflip,transpose=1";
            case 180: return "vflip";
            case 270: return "hflip,transpose=2";
            default:  return "hflip";
        }
    }
}

static int forma_is_intra_only_codec(enum AVCodecID id) {
    switch (id) {
        case AV_CODEC_ID_RAWVIDEO:
        case AV_CODEC_ID_MJPEG:
        case AV_CODEC_ID_PNG:
        case AV_CODEC_ID_BMP:
        case AV_CODEC_ID_TIFF:
        case AV_CODEC_ID_WEBP:
        case AV_CODEC_ID_PRORES:
            return 1;
        default:
            return 0;
    }
}

/* =========================================================================
 * Public API: forma_media_ffmpeg_version
 * ========================================================================= */

const char *forma_media_ffmpeg_version(void) {
    return av_version_info();
}

/* =========================================================================
 * Public API: forma_media_probe
 * ========================================================================= */

int32_t forma_media_probe(
    const char *input_path,
    FormaProbeResult *out_result,
    char *err_buf,
    size_t err_buf_len
) {
    forma_clear_err(err_buf, err_buf_len);
    if (!input_path || input_path[0] == '\0' || !out_result) {
        forma_set_err(err_buf, err_buf_len, "invalid probe arguments");
        return FORMA_ERR_INVALID_ARG;
    }

    forma_init_logging_once();
    memset(out_result, 0, sizeof(*out_result));

    AVFormatContext *fmt_ctx = NULL;
    int32_t status = FORMA_OK;

    int ret = avformat_open_input(&fmt_ctx, input_path, NULL, NULL);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to open input", ret);
        status = forma_map_av_err(ret, 0);
        goto cleanup;
    }

    ret = avformat_find_stream_info(fmt_ctx, NULL);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to inspect input streams", ret);
        status = forma_map_av_err(ret, 0);
        goto cleanup;
    }

    int v_idx = forma_find_primary_video_stream(fmt_ctx);
    int a_idx = forma_find_primary_audio_stream(fmt_ctx);

    if (fmt_ctx->iformat && fmt_ctx->iformat->name) {
        forma_copy_str(out_result->format_name, sizeof(out_result->format_name),
                       fmt_ctx->iformat->name);
    }

    out_result->duration_secs = forma_extract_duration_secs(fmt_ctx, v_idx, a_idx);

    if (v_idx >= 0) {
        AVStream *vs = fmt_ctx->streams[v_idx];
        out_result->has_video = 1;

        int32_t cw_deg = 0;
        int hflip = 0;
        forma_get_stream_transform(vs, NULL, &cw_deg, &hflip);
        out_result->rotation_degrees = cw_deg;

        uint32_t w = vs->codecpar->width > 0 ? (uint32_t)vs->codecpar->width : 0;
        uint32_t h = vs->codecpar->height > 0 ? (uint32_t)vs->codecpar->height : 0;
        if (cw_deg == 90 || cw_deg == 270) {
            uint32_t tmp = w;
            w = h;
            h = tmp;
        }
        out_result->width = w;
        out_result->height = h;

        AVRational fr = av_guess_frame_rate(fmt_ctx, vs, NULL);
        if (fr.num > 0 && fr.den > 0) {
            double fps = av_q2d(fr);
            if (isfinite(fps) && fps > 0.0) {
                out_result->video_fps = fps;
            }
        }

        forma_copy_str(out_result->video_codec, sizeof(out_result->video_codec),
                       avcodec_get_name(vs->codecpar->codec_id));

        const char *pf_name = av_get_pix_fmt_name((enum AVPixelFormat)vs->codecpar->format);
        if (pf_name) {
            forma_copy_str(out_result->video_pix_fmt, sizeof(out_result->video_pix_fmt), pf_name);
        }
    }

    if (a_idx >= 0) {
        AVStream *as = fmt_ctx->streams[a_idx];
        out_result->has_audio = 1;
        out_result->audio_sample_rate = as->codecpar->sample_rate;
        out_result->audio_channels = as->codecpar->ch_layout.nb_channels;
        forma_copy_str(out_result->audio_codec, sizeof(out_result->audio_codec),
                       avcodec_get_name(as->codecpar->codec_id));
    }

cleanup:
    if (fmt_ctx) {
        avformat_close_input(&fmt_ctx);
    }
    return status;
}

/* =========================================================================
 * Public API: forma_media_thumbnail
 * ========================================================================= */

static int forma_decode_thumbnail_at_seek(
    AVFormatContext *fmt_ctx,
    int v_idx,
    AVCodecContext *dec_ctx,
    int64_t origin_us,
    double target_secs,
    AVPacket *pkt,
    AVFrame *tmp_frame,
    AVFrame *best_frame
) {
    AVStream *vs = fmt_ctx->streams[v_idx];
    int64_t seek_ts_us = origin_us;
    if (target_secs > 0.0) {
        seek_ts_us = origin_us + (int64_t)llround(target_secs * (double)AV_TIME_BASE);
    }

    av_seek_frame(fmt_ctx, -1, seek_ts_us, AVSEEK_FLAG_BACKWARD);
    avcodec_flush_buffers(dec_ctx);
    av_frame_unref(best_frame);

    int have_frame = 0;
    int decoded_count = 0;
    int reached_target = 0;
    const int max_decode_after_seek = 240;

    while (!reached_target && av_read_frame(fmt_ctx, pkt) >= 0) {
        if (pkt->stream_index != v_idx) {
            av_packet_unref(pkt);
            continue;
        }
        int send_ret = avcodec_send_packet(dec_ctx, pkt);
        av_packet_unref(pkt);
        if (send_ret < 0 && send_ret != AVERROR(EAGAIN)) {
            continue;
        }

        while (avcodec_receive_frame(dec_ctx, tmp_frame) == 0) {
            av_frame_unref(best_frame);
            av_frame_move_ref(best_frame, tmp_frame);
            have_frame = 1;
            decoded_count++;

            if (target_secs <= 0.0 || decoded_count >= max_decode_after_seek) {
                reached_target = 1;
                break;
            }

            int64_t pts = (best_frame->best_effort_timestamp != AV_NOPTS_VALUE)
                              ? best_frame->best_effort_timestamp
                              : best_frame->pts;
            if (pts != AV_NOPTS_VALUE && vs->time_base.num > 0 && vs->time_base.den > 0) {
                int64_t pts_us = av_rescale_q(pts, vs->time_base, AV_TIME_BASE_Q);
                if (pts_us >= seek_ts_us - 20000) {
                    reached_target = 1;
                    break;
                }
            } else {
                reached_target = 1;
                break;
            }
        }
    }

    if (!reached_target) {
        avcodec_send_packet(dec_ctx, NULL);
        while (avcodec_receive_frame(dec_ctx, tmp_frame) == 0) {
            av_frame_unref(best_frame);
            av_frame_move_ref(best_frame, tmp_frame);
            have_frame = 1;
            if (target_secs <= 0.0) {
                break;
            }
            int64_t pts = (best_frame->best_effort_timestamp != AV_NOPTS_VALUE)
                              ? best_frame->best_effort_timestamp
                              : best_frame->pts;
            if (pts != AV_NOPTS_VALUE && vs->time_base.num > 0 && vs->time_base.den > 0) {
                int64_t pts_us = av_rescale_q(pts, vs->time_base, AV_TIME_BASE_Q);
                if (pts_us >= seek_ts_us - 20000) {
                    break;
                }
            }
        }
    }

    return have_frame;
}

int32_t forma_media_thumbnail(
    const char *input_path,
    double seek_secs,
    uint32_t width,
    uint32_t height,
    uint8_t *out_rgba,
    size_t out_rgba_len,
    char *err_buf,
    size_t err_buf_len
) {
    forma_clear_err(err_buf, err_buf_len);
    if (!input_path || input_path[0] == '\0' || width == 0 || height == 0 || !out_rgba) {
        forma_set_err(err_buf, err_buf_len, "invalid thumbnail arguments");
        return FORMA_ERR_INVALID_ARG;
    }
    if ((size_t)width > SIZE_MAX / 4 || (size_t)height > (SIZE_MAX / 4) / (size_t)width) {
        forma_set_err(err_buf, err_buf_len, "thumbnail dimensions overflow buffer size");
        return FORMA_ERR_INVALID_ARG;
    }
    size_t required_bytes = (size_t)width * (size_t)height * 4;
    if (out_rgba_len < required_bytes) {
        forma_set_err(err_buf, err_buf_len, "output RGBA buffer too small");
        return FORMA_ERR_INVALID_ARG;
    }

    forma_init_logging_once();

    AVFormatContext *fmt_ctx = NULL;
    AVCodecContext *dec_ctx = NULL;
    AVPacket *pkt = NULL;
    AVFrame *tmp_frame = NULL;
    AVFrame *best_frame = NULL;
    AVFrame *rgba_frame = NULL;
    AVFilterGraph *graph = NULL;
    AVFilterInOut *inputs = NULL;
    AVFilterInOut *outputs = NULL;
    int32_t status = FORMA_OK;

    int ret = avformat_open_input(&fmt_ctx, input_path, NULL, NULL);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to open input for thumbnail", ret);
        status = forma_map_av_err(ret, 0);
        goto cleanup;
    }

    ret = avformat_find_stream_info(fmt_ctx, NULL);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to find stream info for thumbnail", ret);
        status = forma_map_av_err(ret, 0);
        goto cleanup;
    }

    int v_idx = forma_find_primary_video_stream(fmt_ctx);
    if (v_idx < 0) {
        forma_set_err(err_buf, err_buf_len, "no video stream found in file");
        status = FORMA_ERR_NO_STREAM;
        goto cleanup;
    }

    AVStream *vs = fmt_ctx->streams[v_idx];
    const AVCodec *dec = avcodec_find_decoder(vs->codecpar->codec_id);
    if (!dec) {
        forma_set_err(err_buf, err_buf_len, "unsupported video codec: %s",
                      avcodec_get_name(vs->codecpar->codec_id));
        status = FORMA_ERR_UNSUPPORTED;
        goto cleanup;
    }

    dec_ctx = avcodec_alloc_context3(dec);
    if (!dec_ctx) {
        forma_set_err(err_buf, err_buf_len, "failed to allocate thumbnail decoder context");
        status = FORMA_ERR_OOM;
        goto cleanup;
    }
    ret = avcodec_parameters_to_context(dec_ctx, vs->codecpar);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to copy decoder parameters", ret);
        status = forma_map_av_err(ret, 0);
        goto cleanup;
    }
    dec_ctx->pkt_timebase = vs->time_base;
    dec_ctx->thread_count = 1;

    ret = avcodec_open2(dec_ctx, dec, NULL);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to open video decoder", ret);
        status = forma_map_av_err(ret, 0);
        goto cleanup;
    }

    pkt = av_packet_alloc();
    tmp_frame = av_frame_alloc();
    best_frame = av_frame_alloc();
    rgba_frame = av_frame_alloc();
    if (!pkt || !tmp_frame || !best_frame || !rgba_frame) {
        forma_set_err(err_buf, err_buf_len, "failed to allocate thumbnail packet/frames");
        status = FORMA_ERR_OOM;
        goto cleanup;
    }

    double duration_secs = forma_extract_duration_secs(fmt_ctx, v_idx, -1);
    int64_t origin_us = (fmt_ctx->start_time != AV_NOPTS_VALUE && fmt_ctx->start_time > 0)
                            ? fmt_ctx->start_time
                            : 0;

    double clamped_seek = (isfinite(seek_secs) && seek_secs > 0.0) ? seek_secs : 0.0;
    if (duration_secs > 0.0) {
        double max_seek = (duration_secs > 0.1) ? (duration_secs - 0.1) : 0.0;
        if (clamped_seek > max_seek) {
            clamped_seek = max_seek;
        }
    }

    int have_frame = forma_decode_thumbnail_at_seek(
        fmt_ctx, v_idx, dec_ctx, origin_us, clamped_seek, pkt, tmp_frame, best_frame
    );

    if (!have_frame && clamped_seek > 0.0) {
        if (duration_secs > 0.5 && clamped_seek >= duration_secs - 0.5) {
            double eof_retry = (duration_secs > 0.5) ? (duration_secs - 0.5) : 0.0;
            have_frame = forma_decode_thumbnail_at_seek(
                fmt_ctx, v_idx, dec_ctx, origin_us, eof_retry, pkt, tmp_frame, best_frame
            );
        }
        if (!have_frame) {
            have_frame = forma_decode_thumbnail_at_seek(
                fmt_ctx, v_idx, dec_ctx, origin_us, 0.0, pkt, tmp_frame, best_frame
            );
        }
    }

    if (!have_frame || best_frame->width <= 0 || best_frame->height <= 0 ||
        best_frame->format == AV_PIX_FMT_NONE) {
        forma_set_err(err_buf, err_buf_len, "failed to extract preview frame");
        status = FORMA_ERR_FFMPEG;
        goto cleanup;
    }

    int32_t cw_deg = 0;
    int hflip = 0;
    forma_get_stream_transform(vs, best_frame, &cw_deg, &hflip);
    const char *autorot = forma_autorotate_filter_str(cw_deg, hflip);

    graph = avfilter_graph_alloc();
    if (!graph) {
        forma_set_err(err_buf, err_buf_len, "failed to allocate thumbnail filter graph");
        status = FORMA_ERR_OOM;
        goto cleanup;
    }

    const AVFilter *buffer_flt = avfilter_get_by_name("buffer");
    const AVFilter *sink_flt = avfilter_get_by_name("buffersink");
    if (!buffer_flt || !sink_flt) {
        forma_set_err(err_buf, err_buf_len, "buffer/buffersink filters missing");
        status = FORMA_ERR_UNSUPPORTED;
        goto cleanup;
    }

    AVRational tb = (vs->time_base.num > 0 && vs->time_base.den > 0)
                        ? vs->time_base
                        : (AVRational){1, 25};
    AVRational sar = (best_frame->sample_aspect_ratio.num > 0 &&
                      best_frame->sample_aspect_ratio.den > 0)
                         ? best_frame->sample_aspect_ratio
                         : (AVRational){1, 1};

    char src_args[256];
    snprintf(src_args, sizeof(src_args),
             "video_size=%dx%d:pix_fmt=%d:time_base=%d/%d:pixel_aspect=%d/%d",
             best_frame->width, best_frame->height, best_frame->format,
             tb.num, tb.den, sar.num, sar.den);

    AVFilterContext *src_ctx = NULL;
    AVFilterContext *sink_ctx = NULL;

    ret = avfilter_graph_create_filter(&src_ctx, buffer_flt, "in", src_args, NULL, graph);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to create thumbnail buffer source", ret);
        status = forma_map_av_err(ret, 0);
        goto cleanup;
    }

    ret = avfilter_graph_create_filter(&sink_ctx, sink_flt, "out", NULL, NULL, graph);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to create thumbnail buffer sink", ret);
        status = forma_map_av_err(ret, 0);
        goto cleanup;
    }

    enum AVPixelFormat rgba_fmt = AV_PIX_FMT_RGBA;
    ret = av_opt_set_bin(sink_ctx, "pix_fmts", (const uint8_t *)&rgba_fmt,
                         (int)sizeof(rgba_fmt), AV_OPT_SEARCH_CHILDREN);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to set thumbnail RGBA sink format", ret);
        status = forma_map_av_err(ret, 0);
        goto cleanup;
    }

    char filter_desc[512];
    if (autorot) {
        snprintf(
            filter_desc, sizeof(filter_desc),
            "%s,scale=%u:%u:force_original_aspect_ratio=decrease:flags=lanczos,"
            "pad=%u:%u:(ow-iw)/2:(oh-ih)/2:color=0x1E1E1E,format=rgba",
            autorot, width, height, width, height
        );
    } else {
        snprintf(
            filter_desc, sizeof(filter_desc),
            "scale=%u:%u:force_original_aspect_ratio=decrease:flags=lanczos,"
            "pad=%u:%u:(ow-iw)/2:(oh-ih)/2:color=0x1E1E1E,format=rgba",
            width, height, width, height
        );
    }

    ret = avfilter_graph_parse2(graph, filter_desc, &inputs, &outputs);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to parse thumbnail filter graph", ret);
        status = forma_map_av_err(ret, 0);
        goto cleanup;
    }
    if (!inputs || inputs->next != NULL || !outputs || outputs->next != NULL) {
        forma_set_err(err_buf, err_buf_len, "unexpected thumbnail filter graph topology");
        status = FORMA_ERR_FFMPEG;
        goto cleanup;
    }

    ret = avfilter_link(src_ctx, 0, inputs->filter_ctx, inputs->pad_idx);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to link thumbnail input filter", ret);
        status = forma_map_av_err(ret, 0);
        goto cleanup;
    }
    ret = avfilter_link(outputs->filter_ctx, outputs->pad_idx, sink_ctx, 0);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to link thumbnail output filter", ret);
        status = forma_map_av_err(ret, 0);
        goto cleanup;
    }
    avfilter_inout_free(&inputs);
    avfilter_inout_free(&outputs);

    ret = avfilter_graph_config(graph, NULL);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to configure thumbnail filter graph", ret);
        status = forma_map_av_err(ret, 0);
        goto cleanup;
    }

    best_frame->pts = 0;
    ret = av_buffersrc_add_frame_flags(src_ctx, best_frame, AV_BUFFERSRC_FLAG_KEEP_REF);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to push thumbnail frame to filter", ret);
        status = forma_map_av_err(ret, 0);
        goto cleanup;
    }
    ret = av_buffersrc_add_frame_flags(src_ctx, NULL, 0);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to flush thumbnail filter", ret);
        status = forma_map_av_err(ret, 0);
        goto cleanup;
    }

    ret = av_buffersink_get_frame(sink_ctx, rgba_frame);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to pull RGBA thumbnail frame", ret);
        status = forma_map_av_err(ret, 0);
        goto cleanup;
    }

    if (rgba_frame->width != (int)width || rgba_frame->height != (int)height ||
        rgba_frame->format != AV_PIX_FMT_RGBA || !rgba_frame->data[0]) {
        forma_set_err(err_buf, err_buf_len, "unexpected thumbnail frame geometry (%dx%d fmt=%d)",
                      rgba_frame->width, rgba_frame->height, rgba_frame->format);
        status = FORMA_ERR_FFMPEG;
        goto cleanup;
    }

    size_t row_bytes = (size_t)width * 4;
    for (uint32_t y = 0; y < height; y++) {
        const uint8_t *src_row =
            rgba_frame->data[0] + (ptrdiff_t)y * (ptrdiff_t)rgba_frame->linesize[0];
        memcpy(out_rgba + (size_t)y * row_bytes, src_row, row_bytes);
    }

cleanup:
    avfilter_inout_free(&inputs);
    avfilter_inout_free(&outputs);
    avfilter_graph_free(&graph);
    av_frame_free(&rgba_frame);
    av_frame_free(&best_frame);
    av_frame_free(&tmp_frame);
    av_packet_free(&pkt);
    avcodec_free_context(&dec_ctx);
    if (fmt_ctx) {
        avformat_close_input(&fmt_ctx);
    }
    return status;
}

/* =========================================================================
 * Monotonic packet muxing helper (shared by remux & transcode)
 * ========================================================================= */

static int forma_write_packet_monotonic(
    AVFormatContext *out_ctx,
    AVPacket *pkt,
    int out_stream_idx,
    AVRational src_tb,
    int64_t *last_mux_dts
) {
    AVStream *out_st = out_ctx->streams[out_stream_idx];
    av_packet_rescale_ts(pkt, src_tb, out_st->time_base);
    pkt->stream_index = out_stream_idx;
    pkt->pos = -1;

    if (pkt->dts == AV_NOPTS_VALUE && pkt->pts != AV_NOPTS_VALUE) {
        pkt->dts = pkt->pts;
    } else if (pkt->pts == AV_NOPTS_VALUE && pkt->dts != AV_NOPTS_VALUE) {
        pkt->pts = pkt->dts;
    }

    if (pkt->dts != AV_NOPTS_VALUE) {
        if (*last_mux_dts != AV_NOPTS_VALUE && pkt->dts <= *last_mux_dts) {
            int64_t shift = (*last_mux_dts + 1) - pkt->dts;
            pkt->dts += shift;
            if (pkt->pts != AV_NOPTS_VALUE && pkt->pts < pkt->dts) {
                pkt->pts = pkt->dts;
            }
        }
        *last_mux_dts = pkt->dts;
    }

    return av_interleaved_write_frame(out_ctx, pkt);
}

/* =========================================================================
 * Public API: forma_media_remux_trim
 * ========================================================================= */

static void forma_copy_stream_tag(
    const AVOutputFormat *ofmt,
    const AVCodecParameters *in_par,
    AVCodecParameters *out_par
) {
    if (ofmt && ofmt->codec_tag && in_par->codec_tag != 0 &&
        av_codec_get_id(ofmt->codec_tag, in_par->codec_tag) == in_par->codec_id) {
        out_par->codec_tag = in_par->codec_tag;
    } else {
        out_par->codec_tag = 0;
    }
}

int32_t forma_media_remux_trim(
    const FormaRemuxSpec *spec,
    char *err_buf,
    size_t err_buf_len
) {
    forma_clear_err(err_buf, err_buf_len);
    if (!spec || !spec->input_path || spec->input_path[0] == '\0' ||
        !spec->output_path || spec->output_path[0] == '\0') {
        forma_set_err(err_buf, err_buf_len, "invalid remux specification");
        return FORMA_ERR_INVALID_ARG;
    }

    forma_init_logging_once();

    FormaInterruptState intr = {spec->cancel_cb, spec->user_data, 0};
    if (forma_is_cancelled(&intr)) {
        forma_set_err(err_buf, err_buf_len, "cancelled");
        return FORMA_ERR_CANCELLED;
    }

    AVFormatContext *in_ctx = NULL;
    AVFormatContext *out_ctx = NULL;
    AVBSFContext *audio_bsf = NULL;
    AVDictionary *mux_opts = NULL;
    AVPacket *pkt = NULL;
    AVPacket *bsf_pkt = NULL;
    int32_t status = FORMA_OK;

    in_ctx = avformat_alloc_context();
    if (!in_ctx) {
        forma_set_err(err_buf, err_buf_len, "failed to allocate input format context");
        status = FORMA_ERR_OOM;
        goto cleanup;
    }
    in_ctx->interrupt_callback.callback = forma_interrupt_cb;
    in_ctx->interrupt_callback.opaque = &intr;

    int ret = avformat_open_input(&in_ctx, spec->input_path, NULL, NULL);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to open input", ret);
        status = forma_map_av_err(ret, intr.cancelled);
        goto cleanup;
    }

    ret = avformat_find_stream_info(in_ctx, NULL);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to read input stream info", ret);
        status = forma_map_av_err(ret, intr.cancelled);
        goto cleanup;
    }

    int in_v_idx = forma_find_primary_video_stream(in_ctx);
    if (in_v_idx < 0) {
        forma_set_err(err_buf, err_buf_len, "no video stream found in input");
        status = FORMA_ERR_NO_STREAM;
        goto cleanup;
    }
    int in_a_idx = spec->include_audio ? forma_find_primary_audio_stream(in_ctx) : -1;

    const char *fmt_override =
        (spec->output_format_name && spec->output_format_name[0] != '\0')
            ? spec->output_format_name
            : NULL;

    ret = avformat_alloc_output_context2(&out_ctx, NULL, fmt_override, spec->output_path);
    if (ret < 0 || !out_ctx) {
        forma_set_av_err(err_buf, err_buf_len, "failed to create output muxer context", ret);
        status = forma_map_av_err(ret < 0 ? ret : AVERROR_UNKNOWN, intr.cancelled);
        goto cleanup;
    }
    out_ctx->interrupt_callback.callback = forma_interrupt_cb;
    out_ctx->interrupt_callback.opaque = &intr;
    out_ctx->avoid_negative_ts = AVFMT_AVOID_NEG_TS_MAKE_ZERO;

    /* Create output video stream (index 0) */
    AVStream *in_v_st = in_ctx->streams[in_v_idx];
    AVStream *out_v_st = avformat_new_stream(out_ctx, NULL);
    if (!out_v_st) {
        forma_set_err(err_buf, err_buf_len, "failed to allocate output video stream");
        status = FORMA_ERR_OOM;
        goto cleanup;
    }
    ret = avcodec_parameters_copy(out_v_st->codecpar, in_v_st->codecpar);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to copy video stream parameters", ret);
        status = forma_map_av_err(ret, intr.cancelled);
        goto cleanup;
    }
    forma_copy_stream_tag(out_ctx->oformat, in_v_st->codecpar, out_v_st->codecpar);
    out_v_st->time_base = in_v_st->time_base;
    out_v_st->avg_frame_rate = in_v_st->avg_frame_rate;
    out_v_st->r_frame_rate = in_v_st->r_frame_rate;

    /* Create optional output audio stream (index 1) */
    int out_a_idx = -1;
    if (in_a_idx >= 0) {
        AVStream *in_a_st = in_ctx->streams[in_a_idx];
        AVStream *out_a_st = avformat_new_stream(out_ctx, NULL);
        if (!out_a_st) {
            forma_set_err(err_buf, err_buf_len, "failed to allocate output audio stream");
            status = FORMA_ERR_OOM;
            goto cleanup;
        }
        out_a_idx = out_a_st->index;

        int need_adtstoasc =
            (in_a_st->codecpar->codec_id == AV_CODEC_ID_AAC) &&
            (in_a_st->codecpar->extradata_size == 0) &&
            ((out_ctx->oformat->flags & AVFMT_GLOBALHEADER) != 0);

        if (need_adtstoasc) {
            const AVBitStreamFilter *bsf = av_bsf_get_by_name("aac_adtstoasc");
            if (bsf) {
                ret = av_bsf_alloc(bsf, &audio_bsf);
                if (ret < 0) {
                    forma_set_av_err(err_buf, err_buf_len, "failed to allocate aac_adtstoasc", ret);
                    status = forma_map_av_err(ret, intr.cancelled);
                    goto cleanup;
                }
                ret = avcodec_parameters_copy(audio_bsf->par_in, in_a_st->codecpar);
                if (ret < 0) {
                    forma_set_av_err(err_buf, err_buf_len, "failed to init aac_adtstoasc params", ret);
                    status = forma_map_av_err(ret, intr.cancelled);
                    goto cleanup;
                }
                audio_bsf->time_base_in = in_a_st->time_base;
                ret = av_bsf_init(audio_bsf);
                if (ret < 0) {
                    forma_set_av_err(err_buf, err_buf_len, "failed to init aac_adtstoasc filter", ret);
                    status = forma_map_av_err(ret, intr.cancelled);
                    goto cleanup;
                }
                ret = avcodec_parameters_copy(out_a_st->codecpar, audio_bsf->par_out);
                if (ret < 0) {
                    forma_set_av_err(err_buf, err_buf_len, "failed to copy BSF audio params", ret);
                    status = forma_map_av_err(ret, intr.cancelled);
                    goto cleanup;
                }
            } else {
                ret = avcodec_parameters_copy(out_a_st->codecpar, in_a_st->codecpar);
                if (ret < 0) {
                    forma_set_av_err(err_buf, err_buf_len, "failed to copy audio stream params", ret);
                    status = forma_map_av_err(ret, intr.cancelled);
                    goto cleanup;
                }
            }
        } else {
            ret = avcodec_parameters_copy(out_a_st->codecpar, in_a_st->codecpar);
            if (ret < 0) {
                forma_set_av_err(err_buf, err_buf_len, "failed to copy audio stream params", ret);
                status = forma_map_av_err(ret, intr.cancelled);
                goto cleanup;
            }
        }
        forma_copy_stream_tag(out_ctx->oformat, in_a_st->codecpar, out_a_st->codecpar);
        out_a_st->time_base = audio_bsf ? audio_bsf->time_base_out : in_a_st->time_base;
    }

    if ((out_ctx->oformat->flags & AVFMT_NOFILE) == 0) {
        ret = avio_open2(&out_ctx->pb, spec->output_path, AVIO_FLAG_WRITE,
                         &out_ctx->interrupt_callback, NULL);
        if (ret < 0) {
            forma_set_av_err(err_buf, err_buf_len, "failed to open output file", ret);
            status = forma_map_av_err(ret, intr.cancelled);
            goto cleanup;
        }
    }

    if (spec->faststart && out_ctx->oformat && forma_is_mov_family(out_ctx->oformat->name)) {
        av_dict_set(&mux_opts, "movflags", "+faststart", 0);
    }
    ret = forma_dict_from_kv(&mux_opts, spec->muxer_opts, spec->muxer_opt_count,
                             err_buf, err_buf_len);
    if (ret < 0) {
        status = FORMA_ERR_INVALID_ARG;
        goto cleanup;
    }

    ret = avformat_write_header(out_ctx, &mux_opts);
    av_dict_free(&mux_opts);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to write output header", ret);
        status = forma_map_av_err(ret, intr.cancelled);
        goto cleanup;
    }

    double in_duration = forma_extract_duration_secs(in_ctx, in_v_idx, in_a_idx);
    int64_t origin_us = (in_ctx->start_time != AV_NOPTS_VALUE && in_ctx->start_time > 0)
                            ? in_ctx->start_time
                            : 0;
    int has_start = isfinite(spec->start_secs) && spec->start_secs > 0.0;
    int has_dur = isfinite(spec->duration_secs) && spec->duration_secs > 0.0;

    int64_t start_us = origin_us +
                       (has_start ? (int64_t)llround(spec->start_secs * (double)AV_TIME_BASE) : 0);
    int64_t end_us = has_dur
                         ? (start_us + (int64_t)llround(spec->duration_secs * (double)AV_TIME_BASE))
                         : INT64_MAX;

    double progress_duration = 0.0;
    if (isfinite(spec->expected_duration_secs) && spec->expected_duration_secs > 0.0) {
        progress_duration = spec->expected_duration_secs;
    } else if (has_dur) {
        progress_duration = spec->duration_secs;
    } else if (in_duration > 0.0) {
        progress_duration = has_start ? fmax(0.0, in_duration - spec->start_secs) : in_duration;
    }

    if (has_start) {
        av_seek_frame(in_ctx, -1, start_us, AVSEEK_FLAG_BACKWARD);
    }

    pkt = av_packet_alloc();
    bsf_pkt = av_packet_alloc();
    if (!pkt || !bsf_pkt) {
        forma_set_err(err_buf, err_buf_len, "failed to allocate remux packets");
        status = FORMA_ERR_OOM;
        goto cleanup;
    }

    int intra_video = forma_is_intra_only_codec(in_v_st->codecpar->codec_id);
    int got_video_keyframe = has_start ? 0 : 1;
    int base_set = 0;
    int64_t base_us = start_us;
    int64_t last_mux_dts[2] = {AV_NOPTS_VALUE, AV_NOPTS_VALUE};
    int video_done = 0;
    int audio_done = (in_a_idx < 0);
    int64_t video_packets_written = 0;
    float last_progress = 0.0f;

    while (!video_done || !audio_done) {
        if (forma_is_cancelled(&intr)) {
            forma_set_err(err_buf, err_buf_len, "cancelled");
            status = FORMA_ERR_CANCELLED;
            goto cleanup;
        }

        ret = av_read_frame(in_ctx, pkt);
        if (ret == AVERROR_EOF) {
            break;
        }
        if (ret < 0) {
            forma_set_av_err(err_buf, err_buf_len, "failed while reading input packets", ret);
            status = forma_map_av_err(ret, intr.cancelled);
            goto cleanup;
        }

        int out_idx = -1;
        if (pkt->stream_index == in_v_idx) {
            out_idx = 0;
        } else if (in_a_idx >= 0 && pkt->stream_index == in_a_idx) {
            out_idx = out_a_idx;
        } else {
            av_packet_unref(pkt);
            continue;
        }

        if ((out_idx == 0 && video_done) || (out_idx == out_a_idx && audio_done)) {
            if (has_dur) {
                AVStream *done_st = in_ctx->streams[pkt->stream_index];
                int64_t done_ts = (pkt->pts != AV_NOPTS_VALUE) ? pkt->pts : pkt->dts;
                if (done_ts != AV_NOPTS_VALUE && done_st->time_base.num > 0 &&
                    done_st->time_base.den > 0) {
                    int64_t done_us = av_rescale_q(done_ts, done_st->time_base, AV_TIME_BASE_Q);
                    if (done_us > end_us + 2 * (int64_t)AV_TIME_BASE) {
                        video_done = 1;
                        audio_done = 1;
                    }
                }
            }
            av_packet_unref(pkt);
            continue;
        }

        AVStream *in_st = in_ctx->streams[pkt->stream_index];
        int64_t raw_dts = (pkt->dts != AV_NOPTS_VALUE) ? pkt->dts : pkt->pts;
        int64_t raw_pts = (pkt->pts != AV_NOPTS_VALUE) ? pkt->pts : pkt->dts;
        int64_t pkt_dts_us = (raw_dts != AV_NOPTS_VALUE)
                                 ? av_rescale_q(raw_dts, in_st->time_base, AV_TIME_BASE_Q)
                                 : AV_NOPTS_VALUE;
        int64_t pkt_pts_us = (raw_pts != AV_NOPTS_VALUE)
                                 ? av_rescale_q(raw_pts, in_st->time_base, AV_TIME_BASE_Q)
                                 : AV_NOPTS_VALUE;

        if (!got_video_keyframe) {
            if (out_idx != 0) {
                av_packet_unref(pkt);
                continue;
            }
            if (!intra_video && (pkt->flags & AV_PKT_FLAG_KEY) == 0) {
                av_packet_unref(pkt);
                continue;
            }
            got_video_keyframe = 1;
        }

        if (has_dur && pkt_pts_us != AV_NOPTS_VALUE && pkt_pts_us >= end_us) {
            if (out_idx == 0) {
                video_done = 1;
            } else {
                audio_done = 1;
            }
            av_packet_unref(pkt);
            continue;
        }

        if (!base_set) {
            if (pkt_dts_us != AV_NOPTS_VALUE && pkt_pts_us != AV_NOPTS_VALUE) {
                base_us = (pkt_dts_us < pkt_pts_us) ? pkt_dts_us : pkt_pts_us;
            } else if (pkt_dts_us != AV_NOPTS_VALUE) {
                base_us = pkt_dts_us;
            } else if (pkt_pts_us != AV_NOPTS_VALUE) {
                base_us = pkt_pts_us;
            } else {
                base_us = 0;
            }
            base_set = 1;
        }

        /* When trimming from a seek point, drop audio packets strictly before base_us */
        if (has_start && out_idx != 0 && pkt_pts_us != AV_NOPTS_VALUE &&
            pkt_pts_us < base_us - 50000) {
            av_packet_unref(pkt);
            continue;
        }

        int64_t base_in_tb = av_rescale_q(base_us, AV_TIME_BASE_Q, in_st->time_base);
        if (pkt->pts != AV_NOPTS_VALUE) {
            pkt->pts -= base_in_tb;
        }
        if (pkt->dts != AV_NOPTS_VALUE) {
            pkt->dts -= base_in_tb;
        }

        if (out_idx == out_a_idx && audio_bsf) {
            ret = av_bsf_send_packet(audio_bsf, pkt);
            av_packet_unref(pkt);
            if (ret < 0) {
                forma_set_av_err(err_buf, err_buf_len, "aac_adtstoasc send failed", ret);
                status = forma_map_av_err(ret, intr.cancelled);
                goto cleanup;
            }
            while ((ret = av_bsf_receive_packet(audio_bsf, bsf_pkt)) >= 0) {
                ret = forma_write_packet_monotonic(
                    out_ctx, bsf_pkt, out_a_idx, audio_bsf->time_base_out, &last_mux_dts[1]
                );
                av_packet_unref(bsf_pkt);
                if (ret < 0) {
                    forma_set_av_err(err_buf, err_buf_len, "failed to write audio packet", ret);
                    status = forma_map_av_err(ret, intr.cancelled);
                    goto cleanup;
                }
            }
            if (ret != AVERROR(EAGAIN) && ret != AVERROR_EOF) {
                forma_set_av_err(err_buf, err_buf_len, "aac_adtstoasc receive failed", ret);
                status = forma_map_av_err(ret, intr.cancelled);
                goto cleanup;
            }
        } else {
            double out_time_secs = 0.0;
            if (pkt->pts != AV_NOPTS_VALUE && in_st->time_base.den > 0) {
                out_time_secs = (double)pkt->pts * av_q2d(in_st->time_base);
            }
            ret = forma_write_packet_monotonic(
                out_ctx, pkt, out_idx, in_st->time_base, &last_mux_dts[out_idx]
            );
            av_packet_unref(pkt);
            if (ret < 0) {
                forma_set_av_err(err_buf, err_buf_len, "failed to write output packet", ret);
                status = forma_map_av_err(ret, intr.cancelled);
                goto cleanup;
            }
            if (out_idx == 0) {
                video_packets_written++;
                forma_emit_progress(spec->progress_cb, spec->user_data, 1,
                                    progress_duration, out_time_secs, 0.99f, &last_progress);
            }
        }
    }

    if (audio_bsf) {
        ret = av_bsf_send_packet(audio_bsf, NULL);
        if (ret >= 0) {
            while ((ret = av_bsf_receive_packet(audio_bsf, bsf_pkt)) >= 0) {
                ret = forma_write_packet_monotonic(
                    out_ctx, bsf_pkt, out_a_idx, audio_bsf->time_base_out, &last_mux_dts[1]
                );
                av_packet_unref(bsf_pkt);
                if (ret < 0) {
                    forma_set_av_err(err_buf, err_buf_len, "failed to flush audio BSF packet", ret);
                    status = forma_map_av_err(ret, intr.cancelled);
                    goto cleanup;
                }
            }
        }
    }

    if (video_packets_written == 0) {
        forma_set_err(err_buf, err_buf_len, "no video packets found in requested trim range");
        status = FORMA_ERR_FFMPEG;
        goto cleanup;
    }

    if (forma_is_cancelled(&intr)) {
        forma_set_err(err_buf, err_buf_len, "cancelled");
        status = FORMA_ERR_CANCELLED;
        goto cleanup;
    }

    ret = av_write_trailer(out_ctx);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to write output trailer", ret);
        status = forma_map_av_err(ret, intr.cancelled);
        goto cleanup;
    }

cleanup:
    av_dict_free(&mux_opts);
    av_packet_free(&bsf_pkt);
    av_packet_free(&pkt);
    av_bsf_free(&audio_bsf);
    if (out_ctx) {
        if (out_ctx->pb && (!out_ctx->oformat || (out_ctx->oformat->flags & AVFMT_NOFILE) == 0)) {
            avio_closep(&out_ctx->pb);
        }
        avformat_free_context(out_ctx);
    }
    if (in_ctx) {
        avformat_close_input(&in_ctx);
    }
    return status;
}

/* =========================================================================
 * Transcode pipeline internal state & helpers
 * ========================================================================= */

typedef struct FormaTranscodeCtx {
    const FormaTranscodeSpec *spec;
    FormaInterruptState intr;
    char *err_buf;
    size_t err_buf_len;

    AVFormatContext *in_ctx;
    AVFormatContext *out_ctx;

    int want_video;
    int want_audio;
    int in_v_idx;
    int in_a_idx;
    int out_v_idx;
    int out_a_idx;

    AVCodecContext *vdec_ctx;
    AVCodecContext *adec_ctx;
    AVCodecContext *venc_ctx;
    AVCodecContext *aenc_ctx;
    const AVCodec *venc;
    const AVCodec *aenc;

    AVFilterGraph *vgraph;
    AVFilterContext *vsrc_ctx;
    AVFilterContext *vsink_ctx;

    AVFilterGraph *agraph;
    AVFilterContext *asrc_ctx;
    AVFilterContext *asink_ctx;
    AVChannelLayout in_ch_layout;
    int in_ch_layout_valid;

    AVPacket *in_pkt;
    AVPacket *enc_pkt;
    AVFrame *dec_frame;
    AVFrame *filt_frame;
    AVFrame *pad_frame;

    int has_start;
    int has_dur;
    int64_t trim_start_us;
    int64_t trim_end_us;

    int video_input_done;
    int audio_input_done;
    int64_t video_frames_encoded;
    int64_t audio_frames_encoded;
    int64_t v_fallback_pts;
    int64_t a_fallback_pts;
    int64_t last_v_enc_pts;
    int64_t next_audio_pts;
    int audio_pts_init;
    int64_t last_mux_dts[2];

    double progress_duration;
    float last_progress;
} FormaTranscodeCtx;

static int forma_configure_video_pipeline(
    FormaTranscodeCtx *tc,
    int init_w,
    int init_h,
    enum AVPixelFormat init_pix_fmt,
    AVRational init_sar,
    const AVFrame *probe_frame
) {
    AVStream *in_v_st = tc->in_ctx->streams[tc->in_v_idx];
    const FormaTranscodeSpec *spec = tc->spec;

    tc->venc_ctx = avcodec_alloc_context3(tc->venc);
    if (!tc->venc_ctx) {
        forma_set_err(tc->err_buf, tc->err_buf_len, "failed to allocate video encoder context");
        return AVERROR(ENOMEM);
    }
    if (forma_str_ieq(spec->video_codec, "mjpeg")) {
        tc->venc_ctx->strict_std_compliance = FF_COMPLIANCE_UNOFFICIAL;
    }

    tc->vgraph = avfilter_graph_alloc();
    if (!tc->vgraph) {
        forma_set_err(tc->err_buf, tc->err_buf_len, "failed to allocate video filter graph");
        return AVERROR(ENOMEM);
    }

    const AVFilter *buffer_flt = avfilter_get_by_name("buffer");
    const AVFilter *sink_flt = avfilter_get_by_name("buffersink");
    if (!buffer_flt || !sink_flt) {
        forma_set_err(tc->err_buf, tc->err_buf_len, "video buffer/buffersink filters missing");
        return AVERROR_FILTER_NOT_FOUND;
    }

    AVRational src_tb = (in_v_st->time_base.num > 0 && in_v_st->time_base.den > 0)
                            ? in_v_st->time_base
                            : (AVRational){1, 25};
    AVRational sar = (init_sar.num > 0 && init_sar.den > 0) ? init_sar : (AVRational){1, 1};
    AVRational src_fr = av_guess_frame_rate(tc->in_ctx, in_v_st, NULL);

    char src_args[256];
    if (src_fr.num > 0 && src_fr.den > 0) {
        snprintf(src_args, sizeof(src_args),
                 "video_size=%dx%d:pix_fmt=%d:time_base=%d/%d:pixel_aspect=%d/%d:frame_rate=%d/%d",
                 init_w, init_h, (int)init_pix_fmt,
                 src_tb.num, src_tb.den, sar.num, sar.den, src_fr.num, src_fr.den);
    } else {
        snprintf(src_args, sizeof(src_args),
                 "video_size=%dx%d:pix_fmt=%d:time_base=%d/%d:pixel_aspect=%d/%d",
                 init_w, init_h, (int)init_pix_fmt,
                 src_tb.num, src_tb.den, sar.num, sar.den);
    }

    int ret = avfilter_graph_create_filter(&tc->vsrc_ctx, buffer_flt, "in", src_args, NULL,
                                           tc->vgraph);
    if (ret < 0) {
        forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to create video buffer source", ret);
        return ret;
    }

    ret = avfilter_graph_create_filter(&tc->vsink_ctx, sink_flt, "out", NULL, NULL, tc->vgraph);
    if (ret < 0) {
        forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to create video buffer sink", ret);
        return ret;
    }

    /* Negotiate pixel format constraints on buffersink */
    if (spec->video_pix_fmt && spec->video_pix_fmt[0] != '\0') {
        enum AVPixelFormat forced = av_get_pix_fmt(spec->video_pix_fmt);
        if (forced == AV_PIX_FMT_NONE) {
            forma_set_err(tc->err_buf, tc->err_buf_len, "unknown pixel format: %s",
                          spec->video_pix_fmt);
            return AVERROR(EINVAL);
        }
        ret = av_opt_set_bin(tc->vsink_ctx, "pix_fmts", (const uint8_t *)&forced,
                             (int)sizeof(forced), AV_OPT_SEARCH_CHILDREN);
    } else if (forma_str_ieq(spec->video_codec, "libx264") ||
               forma_str_ieq(spec->video_codec, "libvpx-vp9") ||
               forma_str_ieq(spec->video_codec, "mpeg4")) {
        enum AVPixelFormat yuv420p = AV_PIX_FMT_YUV420P;
        ret = av_opt_set_bin(tc->vsink_ctx, "pix_fmts", (const uint8_t *)&yuv420p,
                             (int)sizeof(yuv420p), AV_OPT_SEARCH_CHILDREN);
    } else if (forma_str_ieq(spec->video_codec, "mjpeg")) {
        static const enum AVPixelFormat mjpeg_fmts[] = {
            AV_PIX_FMT_YUVJ420P,
            AV_PIX_FMT_YUVJ422P,
            AV_PIX_FMT_YUVJ444P
        };
        ret = av_opt_set_bin(tc->vsink_ctx, "pix_fmts", (const uint8_t *)mjpeg_fmts,
                             (int)sizeof(mjpeg_fmts), AV_OPT_SEARCH_CHILDREN);
    } else {
        const enum AVPixelFormat *enc_fmts = NULL;
        int num_fmts = 0;
        if (avcodec_get_supported_config(tc->venc_ctx, tc->venc, AV_CODEC_CONFIG_PIX_FORMAT, 0,
                                         (const void **)&enc_fmts, &num_fmts) >= 0 &&
            enc_fmts && num_fmts > 0) {
            ret = av_opt_set_bin(tc->vsink_ctx, "pix_fmts", (const uint8_t *)enc_fmts,
                                 num_fmts * (int)sizeof(enum AVPixelFormat),
                                 AV_OPT_SEARCH_CHILDREN);
        } else {
            ret = 0;
        }
    }
    if (ret < 0) {
        forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to configure video sink pix_fmts",
                         ret);
        return ret;
    }

    /* Optional autorotate prepended before user filtergraph */
    const char *autorot = NULL;
    if (!spec->disable_autorotate) {
        int32_t cw_deg = 0;
        int hflip = 0;
        forma_get_stream_transform(in_v_st, probe_frame, &cw_deg, &hflip);
        autorot = forma_autorotate_filter_str(cw_deg, hflip);
    }

    const char *user_vf =
        (spec->video_filtergraph && spec->video_filtergraph[0] != '\0')
            ? spec->video_filtergraph
            : NULL;

    char *combined_vf = NULL;
    const char *active_vf = NULL;
    if (autorot && user_vf) {
        size_t len = strlen(autorot) + 1 + strlen(user_vf) + 1;
        combined_vf = (char *)av_malloc(len);
        if (!combined_vf) {
            forma_set_err(tc->err_buf, tc->err_buf_len, "out of memory building video filtergraph");
            return AVERROR(ENOMEM);
        }
        snprintf(combined_vf, len, "%s,%s", autorot, user_vf);
        active_vf = combined_vf;
    } else if (autorot) {
        active_vf = autorot;
    } else if (user_vf) {
        active_vf = user_vf;
    }

    if (active_vf) {
        AVFilterInOut *inputs = NULL;
        AVFilterInOut *outputs = NULL;
        ret = avfilter_graph_parse2(tc->vgraph, active_vf, &inputs, &outputs);
        av_freep(&combined_vf);
        if (ret < 0) {
            avfilter_inout_free(&inputs);
            avfilter_inout_free(&outputs);
            forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to parse video filtergraph", ret);
            return ret;
        }
        if (!inputs || inputs->next != NULL || !outputs || outputs->next != NULL) {
            avfilter_inout_free(&inputs);
            avfilter_inout_free(&outputs);
            forma_set_err(tc->err_buf, tc->err_buf_len,
                          "video filtergraph must expose exactly one unlinked input and output");
            return AVERROR(EINVAL);
        }
        ret = avfilter_link(tc->vsrc_ctx, 0, inputs->filter_ctx, inputs->pad_idx);
        if (ret >= 0) {
            ret = avfilter_link(outputs->filter_ctx, outputs->pad_idx, tc->vsink_ctx, 0);
        }
        avfilter_inout_free(&inputs);
        avfilter_inout_free(&outputs);
        if (ret < 0) {
            forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to link video filtergraph", ret);
            return ret;
        }
    } else {
        ret = avfilter_link(tc->vsrc_ctx, 0, tc->vsink_ctx, 0);
        if (ret < 0) {
            forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to link video buffer to sink",
                             ret);
            return ret;
        }
    }

    ret = avfilter_graph_config(tc->vgraph, NULL);
    if (ret < 0) {
        forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to configure video filtergraph", ret);
        return ret;
    }

    int out_w = av_buffersink_get_w(tc->vsink_ctx);
    int out_h = av_buffersink_get_h(tc->vsink_ctx);
    enum AVPixelFormat out_pix_fmt = (enum AVPixelFormat)av_buffersink_get_format(tc->vsink_ctx);
    AVRational out_sar = av_buffersink_get_sample_aspect_ratio(tc->vsink_ctx);
    AVRational vsink_tb = av_buffersink_get_time_base(tc->vsink_ctx);
    AVRational vsink_fr = av_buffersink_get_frame_rate(tc->vsink_ctx);

    AVRational out_fr = (vsink_fr.num > 0 && vsink_fr.den > 0) ? vsink_fr : src_fr;
    if (out_fr.num <= 0 || out_fr.den <= 0) {
        out_fr = (AVRational){25, 1};
    }

    tc->venc_ctx->width = out_w;
    tc->venc_ctx->height = out_h;
    tc->venc_ctx->pix_fmt = out_pix_fmt;
    tc->venc_ctx->sample_aspect_ratio =
        (out_sar.num > 0 && out_sar.den > 0) ? out_sar : (AVRational){1, 1};
    tc->venc_ctx->framerate = out_fr;

    /* Select encoder time_base respecting MPEG-4 16-bit denominator & CFR muxer constraints */
    if (spec->max_video_frames == 1) {
        tc->venc_ctx->time_base = (AVRational){1, 25};
    } else if (forma_str_ieq(spec->video_codec, "mpeg4") ||
               ((tc->out_ctx->oformat->flags & AVFMT_VARIABLE_FPS) == 0 &&
                !forma_str_ieq(spec->video_codec, "gif"))) {
        AVRational cfr = out_fr;
        double fps_val = av_q2d(cfr);
        if (!isfinite(fps_val) || fps_val < 1.0 || fps_val > 240.0) {
            if (in_v_st->avg_frame_rate.num > 0 && in_v_st->avg_frame_rate.den > 0) {
                double avg_val = av_q2d(in_v_st->avg_frame_rate);
                if (isfinite(avg_val) && avg_val >= 1.0 && avg_val <= 240.0) {
                    cfr = in_v_st->avg_frame_rate;
                } else {
                    cfr = (AVRational){30, 1};
                }
            } else {
                cfr = (AVRational){30, 1};
            }
        }
        tc->venc_ctx->framerate = cfr;
        out_fr = cfr;
        AVRational inv_fr = av_inv_q(cfr);
        AVRational reduced = {1, 30};
        if (inv_fr.num > 0 && inv_fr.den > 0) {
            av_reduce(&reduced.num, &reduced.den, inv_fr.num, inv_fr.den, 65535);
            if (reduced.num <= 0 || reduced.den <= 0) {
                reduced = (AVRational){1, 30};
            }
        }
        tc->venc_ctx->time_base = reduced;
    } else if (vsink_tb.num > 0 && vsink_tb.den > 0) {
        tc->venc_ctx->time_base = vsink_tb;
    } else {
        tc->venc_ctx->time_base = av_inv_q(out_fr);
    }

    if (spec->video_bitrate >= 0) {
        tc->venc_ctx->bit_rate = spec->video_bitrate;
    }
    if (isfinite(spec->video_qscale) && spec->video_qscale > 0.0) {
        tc->venc_ctx->flags |= AV_CODEC_FLAG_QSCALE;
        tc->venc_ctx->global_quality = (int)llround(spec->video_qscale * (double)FF_QP2LAMBDA);
    }
    if (forma_str_ieq(spec->video_codec, "mjpeg")) {
        tc->venc_ctx->strict_std_compliance = FF_COMPLIANCE_UNOFFICIAL;
        tc->venc_ctx->color_range = AVCOL_RANGE_JPEG;
    }
    if ((tc->out_ctx->oformat->flags & AVFMT_GLOBALHEADER) != 0) {
        tc->venc_ctx->flags |= AV_CODEC_FLAG_GLOBAL_HEADER;
    }
    tc->venc_ctx->thread_count = (spec->max_video_frames == 1) ? 1 : 0;

    AVDictionary *vopts = NULL;
    ret = forma_dict_from_kv(&vopts, spec->video_opts, spec->video_opt_count,
                             tc->err_buf, tc->err_buf_len);
    if (ret < 0) {
        av_dict_free(&vopts);
        return ret;
    }

    ret = avcodec_open2(tc->venc_ctx, tc->venc, &vopts);
    av_dict_free(&vopts);
    if (ret < 0) {
        forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to open video encoder", ret);
        return ret;
    }

    AVStream *out_v_st = avformat_new_stream(tc->out_ctx, NULL);
    if (!out_v_st) {
        forma_set_err(tc->err_buf, tc->err_buf_len, "failed to allocate output video stream");
        return AVERROR(ENOMEM);
    }
    tc->out_v_idx = out_v_st->index;

    ret = avcodec_parameters_from_context(out_v_st->codecpar, tc->venc_ctx);
    if (ret < 0) {
        forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to copy video encoder parameters",
                         ret);
        return ret;
    }
    out_v_st->time_base = tc->venc_ctx->time_base;
    out_v_st->avg_frame_rate = out_fr;

    return 0;
}

static int forma_configure_audio_pipeline(FormaTranscodeCtx *tc) {
    AVStream *in_a_st = tc->in_ctx->streams[tc->in_a_idx];
    const FormaTranscodeSpec *spec = tc->spec;

    tc->aenc_ctx = avcodec_alloc_context3(tc->aenc);
    if (!tc->aenc_ctx) {
        forma_set_err(tc->err_buf, tc->err_buf_len, "failed to allocate audio encoder context");
        return AVERROR(ENOMEM);
    }

    /* Normalize input channel layout */
    if (tc->adec_ctx->ch_layout.nb_channels > 0 &&
        tc->adec_ctx->ch_layout.order != AV_CHANNEL_ORDER_UNSPEC) {
        int r = av_channel_layout_copy(&tc->in_ch_layout, &tc->adec_ctx->ch_layout);
        if (r < 0) {
            return r;
        }
    } else {
        int nb = (tc->adec_ctx->ch_layout.nb_channels > 0)
                     ? tc->adec_ctx->ch_layout.nb_channels
                     : 2;
        av_channel_layout_default(&tc->in_ch_layout, nb);
    }
    tc->in_ch_layout_valid = 1;

    /* 1. Negotiate output sample format */
    enum AVSampleFormat out_sfmt = tc->adec_ctx->sample_fmt;
    if (out_sfmt == AV_SAMPLE_FMT_NONE) {
        out_sfmt = AV_SAMPLE_FMT_FLTP;
    }
    const enum AVSampleFormat *sfmts = NULL;
    int num_sfmts = 0;
    if (avcodec_get_supported_config(tc->aenc_ctx, tc->aenc, AV_CODEC_CONFIG_SAMPLE_FORMAT, 0,
                                     (const void **)&sfmts, &num_sfmts) >= 0 &&
        sfmts && num_sfmts > 0) {
        int found = 0;
        for (int i = 0; i < num_sfmts; i++) {
            if (sfmts[i] == out_sfmt) {
                found = 1;
                break;
            }
        }
        if (!found) {
            out_sfmt = sfmts[0];
        }
    }

    /* 2. Negotiate output sample rate (critical for libopus: 8k/12k/16k/24k/48k Hz) */
    int in_sr = (tc->adec_ctx->sample_rate > 0) ? tc->adec_ctx->sample_rate : 48000;
    int out_sr = in_sr;
    const int *srates = NULL;
    int num_srates = 0;
    if (avcodec_get_supported_config(tc->aenc_ctx, tc->aenc, AV_CODEC_CONFIG_SAMPLE_RATE, 0,
                                     (const void **)&srates, &num_srates) >= 0 &&
        srates && num_srates > 0) {
        int exact = 0;
        int best_ge = INT_MAX;
        int best_max = 0;
        for (int i = 0; i < num_srates; i++) {
            int sr = srates[i];
            if (sr <= 0) {
                continue;
            }
            if (sr == in_sr) {
                exact = 1;
                out_sr = sr;
                break;
            }
            if (sr > in_sr && sr < best_ge) {
                best_ge = sr;
            }
            if (sr > best_max) {
                best_max = sr;
            }
        }
        if (!exact) {
            if (best_ge != INT_MAX) {
                out_sr = best_ge;
            } else if (best_max > 0) {
                out_sr = best_max;
            }
        }
    }

    /* 3. Negotiate output channel layout */
    AVChannelLayout out_ch_layout = {0};
    const AVChannelLayout *layouts = NULL;
    int num_layouts = 0;
    int ret = 0;

    if (avcodec_get_supported_config(tc->aenc_ctx, tc->aenc, AV_CODEC_CONFIG_CHANNEL_LAYOUT, 0,
                                     (const void **)&layouts, &num_layouts) >= 0 &&
        layouts && num_layouts > 0) {
        int chosen = -1;
        for (int i = 0; i < num_layouts; i++) {
            if (av_channel_layout_compare(&tc->in_ch_layout, &layouts[i]) == 0) {
                chosen = i;
                break;
            }
        }
        if (chosen < 0) {
            for (int i = 0; i < num_layouts; i++) {
                if (layouts[i].nb_channels == tc->in_ch_layout.nb_channels) {
                    chosen = i;
                    break;
                }
            }
        }
        if (chosen < 0 && tc->in_ch_layout.nb_channels >= 2) {
            for (int i = 0; i < num_layouts; i++) {
                if (layouts[i].nb_channels == 2) {
                    chosen = i;
                    break;
                }
            }
        }
        if (chosen < 0) {
            chosen = 0;
        }
        ret = av_channel_layout_copy(&out_ch_layout, &layouts[chosen]);
    } else {
        if (forma_str_ieq(spec->audio_codec, "libopus")) {
            const AVChannelLayout ch_51_side = AV_CHANNEL_LAYOUT_5POINT1;
            const AVChannelLayout ch_51_back = AV_CHANNEL_LAYOUT_5POINT1_BACK;
            if (av_channel_layout_compare(&tc->in_ch_layout, &ch_51_side) == 0) {
                ret = av_channel_layout_copy(&out_ch_layout, &ch_51_back);
            } else if (tc->in_ch_layout.nb_channels > 8 ||
                       tc->in_ch_layout.order != AV_CHANNEL_ORDER_NATIVE) {
                av_channel_layout_default(&out_ch_layout,
                                          tc->in_ch_layout.nb_channels == 1 ? 1 : 2);
            } else {
                ret = av_channel_layout_copy(&out_ch_layout, &tc->in_ch_layout);
            }
        } else if (forma_str_ieq(spec->audio_codec, "flac") &&
                   tc->in_ch_layout.nb_channels > 8) {
            av_channel_layout_default(&out_ch_layout, 2);
        } else {
            ret = av_channel_layout_copy(&out_ch_layout, &tc->in_ch_layout);
        }
    }
    if (ret < 0) {
        av_channel_layout_uninit(&out_ch_layout);
        forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to copy audio channel layout", ret);
        return ret;
    }

    tc->aenc_ctx->sample_fmt = out_sfmt;
    tc->aenc_ctx->sample_rate = out_sr;
    ret = av_channel_layout_copy(&tc->aenc_ctx->ch_layout, &out_ch_layout);
    av_channel_layout_uninit(&out_ch_layout);
    if (ret < 0) {
        forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to assign encoder channel layout",
                         ret);
        return ret;
    }
    tc->aenc_ctx->time_base = (AVRational){1, out_sr};

    if (spec->audio_bitrate >= 0) {
        tc->aenc_ctx->bit_rate = spec->audio_bitrate;
    }
    if (isfinite(spec->audio_qscale) && spec->audio_qscale > 0.0) {
        tc->aenc_ctx->flags |= AV_CODEC_FLAG_QSCALE;
        tc->aenc_ctx->global_quality = (int)llround(spec->audio_qscale * (double)FF_QP2LAMBDA);
    }
    if ((tc->out_ctx->oformat->flags & AVFMT_GLOBALHEADER) != 0) {
        tc->aenc_ctx->flags |= AV_CODEC_FLAG_GLOBAL_HEADER;
    }

    AVDictionary *aopts = NULL;
    ret = forma_dict_from_kv(&aopts, spec->audio_opts, spec->audio_opt_count,
                             tc->err_buf, tc->err_buf_len);
    if (ret < 0) {
        av_dict_free(&aopts);
        return ret;
    }

    ret = avcodec_open2(tc->aenc_ctx, tc->aenc, &aopts);
    av_dict_free(&aopts);
    if (ret < 0) {
        forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to open audio encoder", ret);
        return ret;
    }

    AVStream *out_a_st = avformat_new_stream(tc->out_ctx, NULL);
    if (!out_a_st) {
        forma_set_err(tc->err_buf, tc->err_buf_len, "failed to allocate output audio stream");
        return AVERROR(ENOMEM);
    }
    tc->out_a_idx = out_a_st->index;

    ret = avcodec_parameters_from_context(out_a_st->codecpar, tc->aenc_ctx);
    if (ret < 0) {
        forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to copy audio encoder parameters",
                         ret);
        return ret;
    }
    out_a_st->time_base = tc->aenc_ctx->time_base;

    /* Build audio filtergraph */
    tc->agraph = avfilter_graph_alloc();
    if (!tc->agraph) {
        forma_set_err(tc->err_buf, tc->err_buf_len, "failed to allocate audio filter graph");
        return AVERROR(ENOMEM);
    }

    const AVFilter *abuffer_flt = avfilter_get_by_name("abuffer");
    const AVFilter *asink_flt = avfilter_get_by_name("abuffersink");
    if (!abuffer_flt || !asink_flt) {
        forma_set_err(tc->err_buf, tc->err_buf_len, "abuffer/abuffersink filters missing");
        return AVERROR_FILTER_NOT_FOUND;
    }

    char in_layout_str[128];
    char out_layout_str[128];
    in_layout_str[0] = '\0';
    out_layout_str[0] = '\0';
    av_channel_layout_describe(&tc->in_ch_layout, in_layout_str, sizeof(in_layout_str));
    av_channel_layout_describe(&tc->aenc_ctx->ch_layout, out_layout_str, sizeof(out_layout_str));

    AVRational asrc_tb = (in_a_st->time_base.num > 0 && in_a_st->time_base.den > 0)
                             ? in_a_st->time_base
                             : (AVRational){1, in_sr};
    const char *in_sfmt_name = av_get_sample_fmt_name(tc->adec_ctx->sample_fmt);
    if (!in_sfmt_name) {
        in_sfmt_name = av_get_sample_fmt_name(AV_SAMPLE_FMT_FLTP);
    }

    char asrc_args[320];
    snprintf(asrc_args, sizeof(asrc_args),
             "time_base=%d/%d:sample_rate=%d:sample_fmt=%s:channel_layout=%s",
             asrc_tb.num, asrc_tb.den, in_sr, in_sfmt_name, in_layout_str);

    ret = avfilter_graph_create_filter(&tc->asrc_ctx, abuffer_flt, "ain", asrc_args, NULL,
                                       tc->agraph);
    if (ret < 0) {
        forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to create abuffer source", ret);
        return ret;
    }

    ret = avfilter_graph_create_filter(&tc->asink_ctx, asink_flt, "aout", NULL, NULL, tc->agraph);
    if (ret < 0) {
        forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to create abuffersink", ret);
        return ret;
    }

    ret = av_opt_set_bin(tc->asink_ctx, "sample_fmts", (const uint8_t *)&tc->aenc_ctx->sample_fmt,
                         (int)sizeof(tc->aenc_ctx->sample_fmt), AV_OPT_SEARCH_CHILDREN);
    if (ret >= 0) {
        ret = av_opt_set_bin(tc->asink_ctx, "sample_rates",
                             (const uint8_t *)&tc->aenc_ctx->sample_rate,
                             (int)sizeof(tc->aenc_ctx->sample_rate), AV_OPT_SEARCH_CHILDREN);
    }
    if (ret >= 0) {
        ret = av_opt_set(tc->asink_ctx, "ch_layouts", out_layout_str, AV_OPT_SEARCH_CHILDREN);
    }
    if (ret < 0) {
        forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to configure abuffersink formats",
                         ret);
        return ret;
    }

    if (spec->audio_filtergraph && spec->audio_filtergraph[0] != '\0') {
        AVFilterInOut *ainputs = NULL;
        AVFilterInOut *aoutputs = NULL;
        ret = avfilter_graph_parse2(tc->agraph, spec->audio_filtergraph, &ainputs, &aoutputs);
        if (ret < 0) {
            avfilter_inout_free(&ainputs);
            avfilter_inout_free(&aoutputs);
            forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to parse audio filtergraph",
                             ret);
            return ret;
        }
        if (!ainputs || ainputs->next != NULL || !aoutputs || aoutputs->next != NULL) {
            avfilter_inout_free(&ainputs);
            avfilter_inout_free(&aoutputs);
            forma_set_err(tc->err_buf, tc->err_buf_len,
                          "audio filtergraph must expose exactly one unlinked input and output");
            return AVERROR(EINVAL);
        }
        ret = avfilter_link(tc->asrc_ctx, 0, ainputs->filter_ctx, ainputs->pad_idx);
        if (ret >= 0) {
            ret = avfilter_link(aoutputs->filter_ctx, aoutputs->pad_idx, tc->asink_ctx, 0);
        }
        avfilter_inout_free(&ainputs);
        avfilter_inout_free(&aoutputs);
        if (ret < 0) {
            forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to link audio filtergraph", ret);
            return ret;
        }
    } else {
        ret = avfilter_link(tc->asrc_ctx, 0, tc->asink_ctx, 0);
        if (ret < 0) {
            forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to link abuffer to abuffersink",
                             ret);
            return ret;
        }
    }

    ret = avfilter_graph_config(tc->agraph, NULL);
    if (ret < 0) {
        forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to configure audio filtergraph",
                         ret);
        return ret;
    }

    if (tc->aenc_ctx->frame_size > 0 &&
        (tc->aenc->capabilities & AV_CODEC_CAP_VARIABLE_FRAME_SIZE) == 0) {
        av_buffersink_set_frame_size(tc->asink_ctx, (unsigned int)tc->aenc_ctx->frame_size);
    }

    return 0;
}

static int forma_drain_encoder(
    FormaTranscodeCtx *tc,
    AVCodecContext *enc_ctx,
    int out_stream_idx,
    int is_video
) {
    int slot = is_video ? 0 : 1;
    while (1) {
        if (forma_is_cancelled(&tc->intr)) {
            return AVERROR_EXIT;
        }
        int ret = avcodec_receive_packet(enc_ctx, tc->enc_pkt);
        if (ret == AVERROR(EAGAIN) || ret == AVERROR_EOF) {
            return 0;
        }
        if (ret < 0) {
            forma_set_av_err(tc->err_buf, tc->err_buf_len,
                             is_video ? "video encoder receive failed"
                                      : "audio encoder receive failed",
                             ret);
            return ret;
        }

        double out_time_secs = 0.0;
        if (tc->enc_pkt->pts != AV_NOPTS_VALUE && enc_ctx->time_base.den > 0) {
            out_time_secs = (double)tc->enc_pkt->pts * av_q2d(enc_ctx->time_base);
        }

        ret = forma_write_packet_monotonic(tc->out_ctx, tc->enc_pkt, out_stream_idx,
                                           enc_ctx->time_base, &tc->last_mux_dts[slot]);
        av_packet_unref(tc->enc_pkt);
        if (ret < 0) {
            forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to mux encoded packet", ret);
            return ret;
        }

        if (is_video || !tc->want_video) {
            forma_emit_progress(tc->spec->progress_cb, tc->spec->user_data,
                                tc->spec->track_progress, tc->progress_duration,
                                out_time_secs, 0.99f, &tc->last_progress);
        }
    }
}

static int forma_drain_video_sink(FormaTranscodeCtx *tc) {
    AVRational vsink_tb = av_buffersink_get_time_base(tc->vsink_ctx);
    int is_cfr_muxer = ((tc->out_ctx->oformat->flags & AVFMT_VARIABLE_FPS) == 0) &&
                       !forma_str_ieq(tc->spec->video_codec, "gif") &&
                       tc->spec->max_video_frames != 1;

    while (1) {
        if (forma_is_cancelled(&tc->intr)) {
            return AVERROR_EXIT;
        }
        if (tc->spec->max_video_frames > 0 &&
            tc->video_frames_encoded >= tc->spec->max_video_frames) {
            tc->video_input_done = 1;
            return 0;
        }

        int ret = av_buffersink_get_frame(tc->vsink_ctx, tc->filt_frame);
        if (ret == AVERROR(EAGAIN) || ret == AVERROR_EOF) {
            return 0;
        }
        if (ret < 0) {
            forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to pull filtered video frame",
                             ret);
            return ret;
        }

        if (tc->filt_frame->pts == AV_NOPTS_VALUE) {
            tc->filt_frame->pts =
                (tc->last_v_enc_pts == AV_NOPTS_VALUE) ? 0 : (tc->last_v_enc_pts + 1);
        } else {
            tc->filt_frame->pts = av_rescale_q(tc->filt_frame->pts, vsink_tb,
                                               tc->venc_ctx->time_base);
        }

        if (tc->last_v_enc_pts != AV_NOPTS_VALUE && tc->filt_frame->pts <= tc->last_v_enc_pts) {
            if (is_cfr_muxer) {
                av_frame_unref(tc->filt_frame);
                continue;
            }
            tc->filt_frame->pts = tc->last_v_enc_pts + 1;
        }
        tc->last_v_enc_pts = tc->filt_frame->pts;
        tc->filt_frame->pict_type = AV_PICTURE_TYPE_NONE;
        if ((tc->venc_ctx->flags & AV_CODEC_FLAG_QSCALE) != 0) {
            tc->filt_frame->quality = tc->venc_ctx->global_quality;
        }

        ret = avcodec_send_frame(tc->venc_ctx, tc->filt_frame);
        av_frame_unref(tc->filt_frame);
        if (ret < 0) {
            forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to send frame to video encoder",
                             ret);
            return ret;
        }
        tc->video_frames_encoded++;

        ret = forma_drain_encoder(tc, tc->venc_ctx, tc->out_v_idx, 1);
        if (ret < 0) {
            return ret;
        }

        if (tc->spec->max_video_frames > 0 &&
            tc->video_frames_encoded >= tc->spec->max_video_frames) {
            tc->video_input_done = 1;
            return 0;
        }
    }
}

static int forma_push_decoded_video(FormaTranscodeCtx *tc, AVFrame *frame) {
    if (tc->video_input_done) {
        return 0;
    }
    AVStream *in_v_st = tc->in_ctx->streams[tc->in_v_idx];
    int64_t pts = (frame->best_effort_timestamp != AV_NOPTS_VALUE)
                      ? frame->best_effort_timestamp
                      : frame->pts;

    if (pts != AV_NOPTS_VALUE && in_v_st->time_base.num > 0 && in_v_st->time_base.den > 0) {
        int64_t pts_us = av_rescale_q(pts, in_v_st->time_base, AV_TIME_BASE_Q);
        if (tc->has_start && pts_us < tc->trim_start_us) {
            return 0;
        }
        if (tc->has_dur && pts_us >= tc->trim_end_us) {
            tc->video_input_done = 1;
            return 0;
        }
        int64_t start_tb = av_rescale_q(tc->trim_start_us, AV_TIME_BASE_Q, in_v_st->time_base);
        frame->pts = pts - start_tb;
        if (frame->pts < 0) {
            frame->pts = 0;
        }

        /* Emit early progress while buffering filters like GIF palettegen hold output */
        if (tc->video_frames_encoded == 0 && tc->spec->track_progress &&
            tc->progress_duration > 0.0) {
            double in_rel_secs = (double)(pts_us - tc->trim_start_us) / (double)AV_TIME_BASE;
            forma_emit_progress(tc->spec->progress_cb, tc->spec->user_data, 1,
                                tc->progress_duration * 2.0, in_rel_secs, 0.49f,
                                &tc->last_progress);
        }
    } else {
        frame->pts = tc->v_fallback_pts++;
    }

    frame->pict_type = AV_PICTURE_TYPE_NONE;
    int ret = av_buffersrc_add_frame_flags(tc->vsrc_ctx, frame, AV_BUFFERSRC_FLAG_KEEP_REF);
    if (ret < 0) {
        forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to feed video filtergraph", ret);
        return ret;
    }
    return forma_drain_video_sink(tc);
}

static int forma_drain_audio_sink(FormaTranscodeCtx *tc) {
    AVRational asink_tb = av_buffersink_get_time_base(tc->asink_ctx);
    int must_pad_small =
        (tc->aenc_ctx->frame_size > 0) &&
        ((tc->aenc->capabilities &
          (AV_CODEC_CAP_VARIABLE_FRAME_SIZE | AV_CODEC_CAP_SMALL_LAST_FRAME)) == 0);

    while (1) {
        if (forma_is_cancelled(&tc->intr)) {
            return AVERROR_EXIT;
        }
        int ret = av_buffersink_get_frame(tc->asink_ctx, tc->filt_frame);
        if (ret == AVERROR(EAGAIN) || ret == AVERROR_EOF) {
            return 0;
        }
        if (ret < 0) {
            forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to pull filtered audio frame",
                             ret);
            return ret;
        }

        if (!tc->audio_pts_init) {
            tc->audio_pts_init = 1;
            if (tc->filt_frame->pts != AV_NOPTS_VALUE && tc->filt_frame->pts > 0 &&
                asink_tb.den > 0) {
                double off_secs = (double)tc->filt_frame->pts * av_q2d(asink_tb);
                if (isfinite(off_secs) && off_secs > 0.0 && off_secs < 5.0) {
                    tc->next_audio_pts = av_rescale_q(tc->filt_frame->pts, asink_tb,
                                                      tc->aenc_ctx->time_base);
                } else {
                    tc->next_audio_pts = 0;
                }
            } else {
                tc->next_audio_pts = 0;
            }
        }

        AVFrame *to_encode = tc->filt_frame;
        if (must_pad_small && tc->filt_frame->nb_samples < tc->aenc_ctx->frame_size) {
            av_frame_unref(tc->pad_frame);
            tc->pad_frame->format = tc->aenc_ctx->sample_fmt;
            tc->pad_frame->sample_rate = tc->aenc_ctx->sample_rate;
            tc->pad_frame->nb_samples = tc->aenc_ctx->frame_size;
            ret = av_channel_layout_copy(&tc->pad_frame->ch_layout, &tc->aenc_ctx->ch_layout);
            if (ret >= 0) {
                ret = av_frame_get_buffer(tc->pad_frame, 0);
            }
            if (ret < 0) {
                av_frame_unref(tc->filt_frame);
                forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to pad final audio frame",
                                 ret);
                return ret;
            }
            av_samples_set_silence(tc->pad_frame->extended_data, 0, tc->pad_frame->nb_samples,
                                   tc->pad_frame->ch_layout.nb_channels,
                                   (enum AVSampleFormat)tc->pad_frame->format);
            av_samples_copy(tc->pad_frame->extended_data, tc->filt_frame->extended_data, 0, 0,
                            tc->filt_frame->nb_samples, tc->pad_frame->ch_layout.nb_channels,
                            (enum AVSampleFormat)tc->pad_frame->format);
            to_encode = tc->pad_frame;
        }

        to_encode->pts = tc->next_audio_pts;
        tc->next_audio_pts += to_encode->nb_samples;

        ret = avcodec_send_frame(tc->aenc_ctx, to_encode);
        av_frame_unref(tc->filt_frame);
        if (to_encode == tc->pad_frame) {
            av_frame_unref(tc->pad_frame);
        }
        if (ret < 0) {
            forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to send frame to audio encoder",
                             ret);
            return ret;
        }
        tc->audio_frames_encoded++;

        ret = forma_drain_encoder(tc, tc->aenc_ctx, tc->out_a_idx, 0);
        if (ret < 0) {
            return ret;
        }
    }
}

static int forma_push_decoded_audio(FormaTranscodeCtx *tc, AVFrame *frame) {
    if (tc->audio_input_done) {
        return 0;
    }
    AVStream *in_a_st = tc->in_ctx->streams[tc->in_a_idx];
    int64_t pts = (frame->best_effort_timestamp != AV_NOPTS_VALUE)
                      ? frame->best_effort_timestamp
                      : frame->pts;

    if (pts != AV_NOPTS_VALUE && in_a_st->time_base.num > 0 && in_a_st->time_base.den > 0) {
        int64_t pts_us = av_rescale_q(pts, in_a_st->time_base, AV_TIME_BASE_Q);
        int64_t dur_us = (frame->sample_rate > 0)
                             ? av_rescale(frame->nb_samples, AV_TIME_BASE, frame->sample_rate)
                             : 0;
        if (tc->has_start && (pts_us + dur_us) <= tc->trim_start_us) {
            return 0;
        }
        if (tc->has_dur && pts_us >= tc->trim_end_us) {
            tc->audio_input_done = 1;
            return 0;
        }
        int64_t start_tb = av_rescale_q(tc->trim_start_us, AV_TIME_BASE_Q, in_a_st->time_base);
        frame->pts = pts - start_tb;
        if (frame->pts < 0) {
            frame->pts = 0;
        }
    } else {
        frame->pts = tc->a_fallback_pts;
        tc->a_fallback_pts += frame->nb_samples;
    }

    if (frame->ch_layout.order == AV_CHANNEL_ORDER_UNSPEC && tc->in_ch_layout_valid) {
        av_channel_layout_copy(&frame->ch_layout, &tc->in_ch_layout);
    }

    int ret = av_buffersrc_add_frame_flags(tc->asrc_ctx, frame, AV_BUFFERSRC_FLAG_KEEP_REF);
    if (ret < 0) {
        forma_set_av_err(tc->err_buf, tc->err_buf_len, "failed to feed audio filtergraph", ret);
        return ret;
    }
    return forma_drain_audio_sink(tc);
}

/* =========================================================================
 * Public API: forma_media_transcode
 * ========================================================================= */

int32_t forma_media_transcode(
    const FormaTranscodeSpec *spec,
    char *err_buf,
    size_t err_buf_len
) {
    forma_clear_err(err_buf, err_buf_len);
    if (!spec || !spec->input_path || spec->input_path[0] == '\0' ||
        !spec->output_path || spec->output_path[0] == '\0') {
        forma_set_err(err_buf, err_buf_len, "invalid transcode specification");
        return FORMA_ERR_INVALID_ARG;
    }

    int want_video = (spec->video_codec != NULL && spec->video_codec[0] != '\0');
    int want_audio = (spec->audio_codec != NULL && spec->audio_codec[0] != '\0');
    if (!want_video && !want_audio) {
        forma_set_err(err_buf, err_buf_len,
                      "transcode spec must enable at least video_codec or audio_codec");
        return FORMA_ERR_INVALID_ARG;
    }

    forma_init_logging_once();

    FormaTranscodeCtx tc;
    memset(&tc, 0, sizeof(tc));
    tc.spec = spec;
    tc.intr.cancel_cb = spec->cancel_cb;
    tc.intr.user_data = spec->user_data;
    tc.err_buf = err_buf;
    tc.err_buf_len = err_buf_len;
    tc.want_video = want_video;
    tc.want_audio = want_audio;
    tc.in_v_idx = -1;
    tc.in_a_idx = -1;
    tc.out_v_idx = -1;
    tc.out_a_idx = -1;
    tc.last_v_enc_pts = AV_NOPTS_VALUE;
    tc.last_mux_dts[0] = AV_NOPTS_VALUE;
    tc.last_mux_dts[1] = AV_NOPTS_VALUE;

    AVDictionary *mux_opts = NULL;
    AVFrame *predecoded_vframe = NULL;
    int32_t status = FORMA_OK;
    int ret = 0;

    if (forma_is_cancelled(&tc.intr)) {
        forma_set_err(err_buf, err_buf_len, "cancelled");
        return FORMA_ERR_CANCELLED;
    }

    /* 1. Open input */
    tc.in_ctx = avformat_alloc_context();
    if (!tc.in_ctx) {
        forma_set_err(err_buf, err_buf_len, "failed to allocate input format context");
        status = FORMA_ERR_OOM;
        goto cleanup;
    }
    tc.in_ctx->interrupt_callback.callback = forma_interrupt_cb;
    tc.in_ctx->interrupt_callback.opaque = &tc.intr;

    ret = avformat_open_input(&tc.in_ctx, spec->input_path, NULL, NULL);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to open input", ret);
        status = forma_map_av_err(ret, tc.intr.cancelled);
        goto cleanup;
    }

    ret = avformat_find_stream_info(tc.in_ctx, NULL);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to read input stream info", ret);
        status = forma_map_av_err(ret, tc.intr.cancelled);
        goto cleanup;
    }

    /* 2. Locate streams */
    if (tc.want_video) {
        tc.in_v_idx = forma_find_primary_video_stream(tc.in_ctx);
        if (tc.in_v_idx < 0) {
            forma_set_err(err_buf, err_buf_len, "no video stream found in input");
            status = FORMA_ERR_NO_STREAM;
            goto cleanup;
        }
    }
    if (tc.want_audio) {
        tc.in_a_idx = forma_find_primary_audio_stream(tc.in_ctx);
        if (tc.in_a_idx < 0) {
            if (spec->audio_optional) {
                tc.want_audio = 0;
            } else {
                forma_set_err(err_buf, err_buf_len, "no audio stream found in input");
                status = FORMA_ERR_NO_STREAM;
                goto cleanup;
            }
        }
    }

    /* 3. Lookup encoders */
    if (tc.want_video) {
        tc.venc = avcodec_find_encoder_by_name(spec->video_codec);
        if (!tc.venc) {
            forma_set_err(err_buf, err_buf_len, "unsupported video encoder: %s",
                          spec->video_codec);
            status = FORMA_ERR_UNSUPPORTED;
            goto cleanup;
        }
    }
    if (tc.want_audio) {
        tc.aenc = avcodec_find_encoder_by_name(spec->audio_codec);
        if (!tc.aenc) {
            forma_set_err(err_buf, err_buf_len, "unsupported audio encoder: %s",
                          spec->audio_codec);
            status = FORMA_ERR_UNSUPPORTED;
            goto cleanup;
        }
    }

    /* 4. Open decoders */
    if (tc.want_video) {
        AVStream *in_v_st = tc.in_ctx->streams[tc.in_v_idx];
        const AVCodec *vdec = avcodec_find_decoder(in_v_st->codecpar->codec_id);
        if (!vdec) {
            forma_set_err(err_buf, err_buf_len, "unsupported video decoder: %s",
                          avcodec_get_name(in_v_st->codecpar->codec_id));
            status = FORMA_ERR_UNSUPPORTED;
            goto cleanup;
        }
        tc.vdec_ctx = avcodec_alloc_context3(vdec);
        if (!tc.vdec_ctx) {
            forma_set_err(err_buf, err_buf_len, "failed to allocate video decoder context");
            status = FORMA_ERR_OOM;
            goto cleanup;
        }
        ret = avcodec_parameters_to_context(tc.vdec_ctx, in_v_st->codecpar);
        if (ret < 0) {
            forma_set_av_err(err_buf, err_buf_len, "failed to copy video decoder params", ret);
            status = forma_map_av_err(ret, tc.intr.cancelled);
            goto cleanup;
        }
        tc.vdec_ctx->pkt_timebase = in_v_st->time_base;
        tc.vdec_ctx->thread_count = (spec->max_video_frames == 1) ? 1 : 0;
        ret = avcodec_open2(tc.vdec_ctx, vdec, NULL);
        if (ret < 0) {
            forma_set_av_err(err_buf, err_buf_len, "failed to open video decoder", ret);
            status = forma_map_av_err(ret, tc.intr.cancelled);
            goto cleanup;
        }
    }

    if (tc.want_audio) {
        AVStream *in_a_st = tc.in_ctx->streams[tc.in_a_idx];
        const AVCodec *adec = avcodec_find_decoder(in_a_st->codecpar->codec_id);
        if (!adec) {
            forma_set_err(err_buf, err_buf_len, "unsupported audio decoder: %s",
                          avcodec_get_name(in_a_st->codecpar->codec_id));
            status = FORMA_ERR_UNSUPPORTED;
            goto cleanup;
        }
        tc.adec_ctx = avcodec_alloc_context3(adec);
        if (!tc.adec_ctx) {
            forma_set_err(err_buf, err_buf_len, "failed to allocate audio decoder context");
            status = FORMA_ERR_OOM;
            goto cleanup;
        }
        ret = avcodec_parameters_to_context(tc.adec_ctx, in_a_st->codecpar);
        if (ret < 0) {
            forma_set_av_err(err_buf, err_buf_len, "failed to copy audio decoder params", ret);
            status = forma_map_av_err(ret, tc.intr.cancelled);
            goto cleanup;
        }
        tc.adec_ctx->pkt_timebase = in_a_st->time_base;
        ret = avcodec_open2(tc.adec_ctx, adec, NULL);
        if (ret < 0) {
            forma_set_av_err(err_buf, err_buf_len, "failed to open audio decoder", ret);
            status = forma_map_av_err(ret, tc.intr.cancelled);
            goto cleanup;
        }
    }

    /* 5. Allocate working packets & frames */
    tc.in_pkt = av_packet_alloc();
    tc.enc_pkt = av_packet_alloc();
    tc.dec_frame = av_frame_alloc();
    tc.filt_frame = av_frame_alloc();
    tc.pad_frame = av_frame_alloc();
    if (!tc.in_pkt || !tc.enc_pkt || !tc.dec_frame || !tc.filt_frame || !tc.pad_frame) {
        forma_set_err(err_buf, err_buf_len, "failed to allocate transcode buffers");
        status = FORMA_ERR_OOM;
        goto cleanup;
    }

    /* 6. Compute trim bounds and seek if requested */
    double in_duration = forma_extract_duration_secs(tc.in_ctx, tc.in_v_idx, tc.in_a_idx);
    int64_t origin_us = (tc.in_ctx->start_time != AV_NOPTS_VALUE && tc.in_ctx->start_time > 0)
                            ? tc.in_ctx->start_time
                            : 0;
    tc.has_start = isfinite(spec->start_secs) && spec->start_secs > 0.0;
    tc.has_dur = isfinite(spec->duration_secs) && spec->duration_secs > 0.0;
    tc.trim_start_us =
        origin_us + (tc.has_start ? (int64_t)llround(spec->start_secs * (double)AV_TIME_BASE) : 0);
    tc.trim_end_us =
        tc.has_dur
            ? (tc.trim_start_us + (int64_t)llround(spec->duration_secs * (double)AV_TIME_BASE))
            : INT64_MAX;

    if (isfinite(spec->expected_duration_secs) && spec->expected_duration_secs > 0.0) {
        tc.progress_duration = spec->expected_duration_secs;
    } else if (tc.has_dur) {
        tc.progress_duration = spec->duration_secs;
    } else if (in_duration > 0.0) {
        tc.progress_duration =
            tc.has_start ? fmax(0.0, in_duration - spec->start_secs) : in_duration;
    }

    if (tc.has_start) {
        av_seek_frame(tc.in_ctx, -1, tc.trim_start_us, AVSEEK_FLAG_BACKWARD);
    }

    /* 7. Allocate output context */
    const char *fmt_override =
        (spec->output_format_name && spec->output_format_name[0] != '\0')
            ? spec->output_format_name
            : NULL;

    ret = avformat_alloc_output_context2(&tc.out_ctx, NULL, fmt_override, spec->output_path);
    if (ret < 0 || !tc.out_ctx) {
        forma_set_av_err(err_buf, err_buf_len, "failed to create output format context", ret);
        status = forma_map_av_err(ret < 0 ? ret : AVERROR_UNKNOWN, tc.intr.cancelled);
        goto cleanup;
    }
    tc.out_ctx->interrupt_callback.callback = forma_interrupt_cb;
    tc.out_ctx->interrupt_callback.opaque = &tc.intr;
    tc.out_ctx->avoid_negative_ts = AVFMT_AVOID_NEG_TS_MAKE_ZERO;

    /* 8. Configure video pipeline (pre-decode 1 frame if pix_fmt/dimensions unknown) */
    if (tc.want_video) {
        int init_w = tc.vdec_ctx->width;
        int init_h = tc.vdec_ctx->height;
        enum AVPixelFormat init_pf = tc.vdec_ctx->pix_fmt;
        AVRational init_sar = tc.vdec_ctx->sample_aspect_ratio;

        if (init_w <= 0 || init_h <= 0 || init_pf == AV_PIX_FMT_NONE) {
            predecoded_vframe = av_frame_alloc();
            if (!predecoded_vframe) {
                forma_set_err(err_buf, err_buf_len, "failed to allocate probe video frame");
                status = FORMA_ERR_OOM;
                goto cleanup;
            }
            int got_probe = 0;
            while (!got_probe && av_read_frame(tc.in_ctx, tc.in_pkt) >= 0) {
                if (tc.in_pkt->stream_index != tc.in_v_idx) {
                    av_packet_unref(tc.in_pkt);
                    continue;
                }
                int sr = avcodec_send_packet(tc.vdec_ctx, tc.in_pkt);
                av_packet_unref(tc.in_pkt);
                if (sr < 0 && sr != AVERROR(EAGAIN)) {
                    continue;
                }
                if (avcodec_receive_frame(tc.vdec_ctx, predecoded_vframe) == 0) {
                    got_probe = 1;
                }
            }
            if (!got_probe) {
                avcodec_send_packet(tc.vdec_ctx, NULL);
                if (avcodec_receive_frame(tc.vdec_ctx, predecoded_vframe) == 0) {
                    got_probe = 1;
                }
            }
            if (!got_probe || predecoded_vframe->width <= 0 || predecoded_vframe->height <= 0 ||
                predecoded_vframe->format == AV_PIX_FMT_NONE) {
                forma_set_err(err_buf, err_buf_len, "could not decode initial video frame");
                status = FORMA_ERR_FFMPEG;
                goto cleanup;
            }
            init_w = predecoded_vframe->width;
            init_h = predecoded_vframe->height;
            init_pf = (enum AVPixelFormat)predecoded_vframe->format;
            init_sar = predecoded_vframe->sample_aspect_ratio;
        }

        ret = forma_configure_video_pipeline(&tc, init_w, init_h, init_pf, init_sar,
                                             predecoded_vframe);
        if (ret < 0) {
            status = (ret == AVERROR(EINVAL)) ? FORMA_ERR_INVALID_ARG
                                              : forma_map_av_err(ret, tc.intr.cancelled);
            goto cleanup;
        }

        if (predecoded_vframe && tc.want_audio) {
            if (av_seek_frame(tc.in_ctx, -1, tc.trim_start_us, AVSEEK_FLAG_BACKWARD) >= 0) {
                avcodec_flush_buffers(tc.vdec_ctx);
                av_frame_free(&predecoded_vframe);
            }
        }
    }

    /* 9. Configure audio pipeline */
    if (tc.want_audio) {
        ret = forma_configure_audio_pipeline(&tc);
        if (ret < 0) {
            status = (ret == AVERROR(EINVAL)) ? FORMA_ERR_INVALID_ARG
                                              : forma_map_av_err(ret, tc.intr.cancelled);
            goto cleanup;
        }
    }

    /* 10. Open output AVIO and write container header */
    ret = forma_dict_from_kv(&mux_opts, spec->muxer_opts, spec->muxer_opt_count,
                             err_buf, err_buf_len);
    if (ret < 0) {
        status = FORMA_ERR_INVALID_ARG;
        goto cleanup;
    }

    if (tc.out_ctx->oformat && tc.out_ctx->oformat->name &&
        strcmp(tc.out_ctx->oformat->name, "image2") == 0 && spec->max_video_frames == 1) {
        if (!av_dict_get(mux_opts, "update", NULL, 0)) {
            av_dict_set(&mux_opts, "update", "1", 0);
        }
    }

    if ((tc.out_ctx->oformat->flags & AVFMT_NOFILE) == 0) {
        ret = avio_open2(&tc.out_ctx->pb, spec->output_path, AVIO_FLAG_WRITE,
                         &tc.out_ctx->interrupt_callback, NULL);
        if (ret < 0) {
            forma_set_av_err(err_buf, err_buf_len, "failed to open output file", ret);
            status = forma_map_av_err(ret, tc.intr.cancelled);
            goto cleanup;
        }
    }

    ret = avformat_write_header(tc.out_ctx, &mux_opts);
    av_dict_free(&mux_opts);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to write output header", ret);
        status = forma_map_av_err(ret, tc.intr.cancelled);
        goto cleanup;
    }

    /* 11. Feed any predecoded initial video frame first */
    if (predecoded_vframe) {
        ret = forma_push_decoded_video(&tc, predecoded_vframe);
        av_frame_free(&predecoded_vframe);
        if (ret < 0) {
            status = forma_map_av_err(ret, tc.intr.cancelled);
            goto cleanup;
        }
    }

    tc.video_input_done = tc.want_video ? tc.video_input_done : 1;
    tc.audio_input_done = tc.want_audio ? 0 : 1;

    /* 12. Main demux -> decode -> filter -> encode -> mux loop */
    while (!tc.video_input_done || !tc.audio_input_done) {
        if (forma_is_cancelled(&tc.intr)) {
            forma_set_err(err_buf, err_buf_len, "cancelled");
            status = FORMA_ERR_CANCELLED;
            goto cleanup;
        }

        ret = av_read_frame(tc.in_ctx, tc.in_pkt);
        if (ret == AVERROR_EOF) {
            break;
        }
        if (ret < 0) {
            forma_set_av_err(err_buf, err_buf_len, "failed reading input packet", ret);
            status = forma_map_av_err(ret, tc.intr.cancelled);
            goto cleanup;
        }

        if (tc.want_video && !tc.video_input_done && tc.in_pkt->stream_index == tc.in_v_idx) {
            ret = avcodec_send_packet(tc.vdec_ctx, tc.in_pkt);
            av_packet_unref(tc.in_pkt);
            if (ret < 0 && ret != AVERROR(EAGAIN)) {
                /* Skip corrupt packet if non-fatal, fail on OOM/cancel */
                if (ret == AVERROR(ENOMEM) || forma_is_cancelled(&tc.intr)) {
                    forma_set_av_err(err_buf, err_buf_len, "video decoder send failed", ret);
                    status = forma_map_av_err(ret, tc.intr.cancelled);
                    goto cleanup;
                }
                continue;
            }
            while (!tc.video_input_done) {
                ret = avcodec_receive_frame(tc.vdec_ctx, tc.dec_frame);
                if (ret == AVERROR(EAGAIN) || ret == AVERROR_EOF) {
                    break;
                }
                if (ret < 0) {
                    forma_set_av_err(err_buf, err_buf_len, "video decoder receive failed", ret);
                    status = forma_map_av_err(ret, tc.intr.cancelled);
                    goto cleanup;
                }
                ret = forma_push_decoded_video(&tc, tc.dec_frame);
                av_frame_unref(tc.dec_frame);
                if (ret < 0) {
                    status = forma_map_av_err(ret, tc.intr.cancelled);
                    goto cleanup;
                }
            }
        } else if (tc.want_audio && !tc.audio_input_done &&
                   tc.in_pkt->stream_index == tc.in_a_idx) {
            ret = avcodec_send_packet(tc.adec_ctx, tc.in_pkt);
            av_packet_unref(tc.in_pkt);
            if (ret < 0 && ret != AVERROR(EAGAIN)) {
                if (ret == AVERROR(ENOMEM) || forma_is_cancelled(&tc.intr)) {
                    forma_set_av_err(err_buf, err_buf_len, "audio decoder send failed", ret);
                    status = forma_map_av_err(ret, tc.intr.cancelled);
                    goto cleanup;
                }
                continue;
            }
            while (!tc.audio_input_done) {
                ret = avcodec_receive_frame(tc.adec_ctx, tc.dec_frame);
                if (ret == AVERROR(EAGAIN) || ret == AVERROR_EOF) {
                    break;
                }
                if (ret < 0) {
                    forma_set_av_err(err_buf, err_buf_len, "audio decoder receive failed", ret);
                    status = forma_map_av_err(ret, tc.intr.cancelled);
                    goto cleanup;
                }
                ret = forma_push_decoded_audio(&tc, tc.dec_frame);
                av_frame_unref(tc.dec_frame);
                if (ret < 0) {
                    status = forma_map_av_err(ret, tc.intr.cancelled);
                    goto cleanup;
                }
            }
        } else {
            if (tc.has_dur && (tc.video_input_done || tc.audio_input_done) &&
                ((tc.want_video && tc.in_pkt->stream_index == tc.in_v_idx) ||
                 (tc.want_audio && tc.in_pkt->stream_index == tc.in_a_idx))) {
                AVStream *done_st = tc.in_ctx->streams[tc.in_pkt->stream_index];
                int64_t done_ts = (tc.in_pkt->pts != AV_NOPTS_VALUE)
                                      ? tc.in_pkt->pts
                                      : tc.in_pkt->dts;
                if (done_ts != AV_NOPTS_VALUE && done_st->time_base.num > 0 &&
                    done_st->time_base.den > 0) {
                    int64_t done_us = av_rescale_q(done_ts, done_st->time_base, AV_TIME_BASE_Q);
                    if (done_us > tc.trim_end_us + 2 * (int64_t)AV_TIME_BASE) {
                        tc.video_input_done = 1;
                        tc.audio_input_done = 1;
                    }
                }
            }
            av_packet_unref(tc.in_pkt);
        }
    }

    /* 13. Flush decoders -> filtergraphs -> encoders */
    if (forma_is_cancelled(&tc.intr)) {
        forma_set_err(err_buf, err_buf_len, "cancelled");
        status = FORMA_ERR_CANCELLED;
        goto cleanup;
    }

    if (tc.want_video) {
        if (!tc.video_input_done) {
            avcodec_send_packet(tc.vdec_ctx, NULL);
            while (!tc.video_input_done) {
                ret = avcodec_receive_frame(tc.vdec_ctx, tc.dec_frame);
                if (ret == AVERROR(EAGAIN) || ret == AVERROR_EOF) {
                    break;
                }
                if (ret < 0) {
                    break;
                }
                ret = forma_push_decoded_video(&tc, tc.dec_frame);
                av_frame_unref(tc.dec_frame);
                if (ret < 0) {
                    status = forma_map_av_err(ret, tc.intr.cancelled);
                    goto cleanup;
                }
            }
        }

        /* Flush video filtergraph (CRITICAL for GIF palettegen + paletteuse & still images) */
        if (spec->max_video_frames <= 0 || tc.video_frames_encoded < spec->max_video_frames) {
            ret = av_buffersrc_add_frame_flags(tc.vsrc_ctx, NULL, 0);
            if (ret < 0) {
                forma_set_av_err(err_buf, err_buf_len, "failed to flush video filtergraph", ret);
                status = forma_map_av_err(ret, tc.intr.cancelled);
                goto cleanup;
            }
            ret = forma_drain_video_sink(&tc);
            if (ret < 0) {
                status = forma_map_av_err(ret, tc.intr.cancelled);
                goto cleanup;
            }
        }

        /* Flush video encoder */
        ret = avcodec_send_frame(tc.venc_ctx, NULL);
        if (ret < 0 && ret != AVERROR_EOF) {
            forma_set_av_err(err_buf, err_buf_len, "failed to flush video encoder", ret);
            status = forma_map_av_err(ret, tc.intr.cancelled);
            goto cleanup;
        }
        ret = forma_drain_encoder(&tc, tc.venc_ctx, tc.out_v_idx, 1);
        if (ret < 0) {
            status = forma_map_av_err(ret, tc.intr.cancelled);
            goto cleanup;
        }
    }

    if (tc.want_audio) {
        if (!tc.audio_input_done) {
            avcodec_send_packet(tc.adec_ctx, NULL);
            while (!tc.audio_input_done) {
                ret = avcodec_receive_frame(tc.adec_ctx, tc.dec_frame);
                if (ret == AVERROR(EAGAIN) || ret == AVERROR_EOF) {
                    break;
                }
                if (ret < 0) {
                    break;
                }
                ret = forma_push_decoded_audio(&tc, tc.dec_frame);
                av_frame_unref(tc.dec_frame);
                if (ret < 0) {
                    status = forma_map_av_err(ret, tc.intr.cancelled);
                    goto cleanup;
                }
            }
        }

        /* Flush audio filtergraph (drains remaining atempo/aresample/frame_size samples) */
        ret = av_buffersrc_add_frame_flags(tc.asrc_ctx, NULL, 0);
        if (ret < 0) {
            forma_set_av_err(err_buf, err_buf_len, "failed to flush audio filtergraph", ret);
            status = forma_map_av_err(ret, tc.intr.cancelled);
            goto cleanup;
        }
        ret = forma_drain_audio_sink(&tc);
        if (ret < 0) {
            status = forma_map_av_err(ret, tc.intr.cancelled);
            goto cleanup;
        }

        /* Flush audio encoder */
        ret = avcodec_send_frame(tc.aenc_ctx, NULL);
        if (ret < 0 && ret != AVERROR_EOF) {
            forma_set_av_err(err_buf, err_buf_len, "failed to flush audio encoder", ret);
            status = forma_map_av_err(ret, tc.intr.cancelled);
            goto cleanup;
        }
        ret = forma_drain_encoder(&tc, tc.aenc_ctx, tc.out_a_idx, 0);
        if (ret < 0) {
            status = forma_map_av_err(ret, tc.intr.cancelled);
            goto cleanup;
        }
    }

    if (tc.want_video && tc.video_frames_encoded == 0) {
        forma_set_err(err_buf, err_buf_len, "no video frames were produced during transcode");
        status = FORMA_ERR_FFMPEG;
        goto cleanup;
    }
    if (!tc.want_video && tc.want_audio && tc.audio_frames_encoded == 0) {
        forma_set_err(err_buf, err_buf_len, "no audio frames were produced during transcode");
        status = FORMA_ERR_FFMPEG;
        goto cleanup;
    }

    if (forma_is_cancelled(&tc.intr)) {
        forma_set_err(err_buf, err_buf_len, "cancelled");
        status = FORMA_ERR_CANCELLED;
        goto cleanup;
    }

    /* 14. Write output trailer */
    ret = av_write_trailer(tc.out_ctx);
    if (ret < 0) {
        forma_set_av_err(err_buf, err_buf_len, "failed to write output trailer", ret);
        status = forma_map_av_err(ret, tc.intr.cancelled);
        goto cleanup;
    }

cleanup:
    av_dict_free(&mux_opts);
    av_frame_free(&predecoded_vframe);
    av_frame_free(&tc.pad_frame);
    av_frame_free(&tc.filt_frame);
    av_frame_free(&tc.dec_frame);
    av_packet_free(&tc.enc_pkt);
    av_packet_free(&tc.in_pkt);
    avfilter_graph_free(&tc.vgraph);
    avfilter_graph_free(&tc.agraph);
    if (tc.in_ch_layout_valid) {
        av_channel_layout_uninit(&tc.in_ch_layout);
    }
    avcodec_free_context(&tc.venc_ctx);
    avcodec_free_context(&tc.aenc_ctx);
    avcodec_free_context(&tc.vdec_ctx);
    avcodec_free_context(&tc.adec_ctx);
    if (tc.out_ctx) {
        if (tc.out_ctx->pb &&
            (!tc.out_ctx->oformat || (tc.out_ctx->oformat->flags & AVFMT_NOFILE) == 0)) {
            avio_closep(&tc.out_ctx->pb);
        }
        avformat_free_context(tc.out_ctx);
    }
    if (tc.in_ctx) {
        avformat_close_input(&tc.in_ctx);
    }
    return status;
}
