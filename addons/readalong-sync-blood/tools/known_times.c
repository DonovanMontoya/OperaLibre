/* known_times.c VOICE < sentences > times   Speaks one sentence per line with a flite voice (slt, rms, awb, kal16) and
 * writes OUT_DIR/N.pcm (16 kHz, 16 bit, mono) and one line per spoken word: sentence, start, end, word, and the written
 * word it belongs to. The times are the synthesiser's own, so they owe nothing to any recogniser or aligner.
 * Build: gcc -O1 known_times.c -o known_times -l:libflite_cmu_us_{slt,rms,awb,kal16}.so.1 -l:libflite_usenglish.so.1
 *        -l:libflite_cmulex.so.1 -l:libflite.so.1 -lm
 * The declarations are flite 2.2's, whose headers are not installed here. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef struct { const char *type; int sample_rate, num_samples, num_channels; short *samples; } wave;
extern int flite_init(void);
extern void *flite_synth_text(const char *, void *);
extern wave *utt_wave(void *);
extern void *utt_relation(void *, const char *);
extern void *relation_head(void *);
extern void *item_next(const void *);
extern float ffeature_float(const void *, const char *);
extern const char *ffeature_string(const void *, const char *);
extern const char *item_feat_string(const void *, const char *);
extern void delete_utterance(void *);
extern void *register_cmu_us_slt(const char *), *register_cmu_us_rms(const char *), *register_cmu_us_awb(const char *), *register_cmu_us_kal16(const char *);
int main(int n, char **a) {
    if (n < 3) return 2;
    flite_init();
    void *v = !strcmp(a[1], "slt") ? register_cmu_us_slt(0) : !strcmp(a[1], "rms") ? register_cmu_us_rms(0) : !strcmp(a[1], "awb") ? register_cmu_us_awb(0) : register_cmu_us_kal16(0);
    char line[8192], path[4096];
    for (int s = 0; fgets(line, sizeof line, stdin); s++) {
        line[strcspn(line, "\n")] = 0;
        void *u = flite_synth_text(line, v);
        wave *w = utt_wave(u);
        if (w->sample_rate != 16000) { fprintf(stderr, "rate %d\n", w->sample_rate); return 1; }
        snprintf(path, sizeof path, "%s/%d.pcm", a[2], s);
        FILE *f = fopen(path, "wb"); fwrite(w->samples, 2, w->num_samples, f); fclose(f);
        for (void *i = relation_head(utt_relation(u, "Word")); i; i = item_next(i))
            printf("%d\t%.4f\t%.4f\t%s\t%s\n", s, ffeature_float(i, "R:SylStructure.daughter1.daughter1.R:Segment.p.end"),
                   ffeature_float(i, "R:SylStructure.daughtern.daughtern.R:Segment.end"), item_feat_string(i, "name"), ffeature_string(i, "R:Token.parent.name"));
        delete_utterance(u);
    }
}
