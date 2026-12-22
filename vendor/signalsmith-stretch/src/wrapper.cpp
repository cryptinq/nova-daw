#include <signalsmith-stretch.h>

#include <cstddef>

using Instance = signalsmith::stretch::SignalsmithStretch<float>;

extern "C" {

Instance *nova_stretch_create(int channels, int block, int interval, bool split, long seed) {
    auto *s = new Instance(seed);
    s->configure(channels, block, interval, split);
    return s;
}

void nova_stretch_destroy(Instance *s) { delete s; }
void nova_stretch_reset(Instance *s) { s->reset(); }
int nova_stretch_input_latency(const Instance *s) { return s->inputLatency(); }
int nova_stretch_output_latency(const Instance *s) { return s->outputLatency(); }

void nova_stretch_set_transpose(Instance *s, float factor, float tonality) {
    s->setTransposeFactor(factor, tonality);
}

void nova_stretch_set_formants(Instance *s, float factor, bool compensate, float base) {
    s->setFormantFactor(factor, compensate);
    s->setFormantBase(base);
}

void nova_stretch_seek(Instance *s, const float *const *input, int n, double rate) {
    s->seek(input, n, rate);
}

void nova_stretch_process(Instance *s, const float *const *input, int in, float *const *output, int out) {
    s->process(input, in, output, out);
}

}
