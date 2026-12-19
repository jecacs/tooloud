// Realtime-safety probe for JUCE 9.0.7 AudioProcessorGraph (headless, offline, no devices, no plugins).
//
// 1. Interposes malloc/calloc/realloc/free/memalign family in the executable and, while "armed" on the
//    calling thread, records every call with a raw backtrace into preallocated storage. Backtraces are
//    symbolised after the measured section with addr2line.
// 2. Runs block-size sequences (fixed, alternating, odd, zero, larger than prepared), MIDI density,
//    MIDI fan-out, and a >=32-channel node through AudioProcessorGraph::processBlock.
// 3. Checks MIDI ordering/rebasing and the playhead seen by internal sub-blocks.
//
// Build: see run_rt_probes.sh. Linux/glibc only.

#include <juce_audio_processors_headless/juce_audio_processors_headless.h>

#include <dlfcn.h>
#include <execinfo.h>

#include <algorithm>
#include <array>
#include <chrono>
#include <cinttypes>
#include <cstdio>
#include <cstring>
#include <map>
#include <string>
#include <vector>

//==============================================================================
// Allocation interposer
extern "C"
{
    void* __libc_malloc (size_t);
    void* __libc_calloc (size_t, size_t);
    void* __libc_realloc (void*, size_t);
    void  __libc_free (void*);
    void* __libc_memalign (size_t, size_t);
}

namespace trace
{
    enum Kind : int { kMalloc, kCalloc, kRealloc, kFree, kMemalign };
    static const char* kindName[] = { "malloc", "calloc", "realloc", "free", "memalign" };

    constexpr int maxFrames = 28;
    struct Event { int kind; size_t bytes; int depth; void* frames[maxFrames]; };

    constexpr size_t capacity = 20000;
    static Event events[capacity];
    static size_t numEvents = 0;
    static size_t dropped = 0;

    static thread_local bool armed = false;
    static thread_local bool inHook = false;

    static inline void record (int kind, size_t bytes)
    {
        if (! armed || inHook)
            return;

        inHook = true;

        if (numEvents < capacity)
        {
            auto& e = events[numEvents++];
            e.kind = kind;
            e.bytes = bytes;
            e.depth = backtrace (e.frames, maxFrames);
        }
        else
        {
            ++dropped;
        }

        inHook = false;
    }
}

extern "C"
{
    void* malloc (size_t n)                 { trace::record (trace::kMalloc, n); return __libc_malloc (n); }
    void* calloc (size_t a, size_t b)       { trace::record (trace::kCalloc, a * b); return __libc_calloc (a, b); }
    void* realloc (void* p, size_t n)       { trace::record (trace::kRealloc, n); return __libc_realloc (p, n); }
    void  free (void* p)                    { if (p != nullptr) trace::record (trace::kFree, 0); __libc_free (p); }
    void* memalign (size_t a, size_t n)     { trace::record (trace::kMemalign, n); return __libc_memalign (a, n); }
    void* aligned_alloc (size_t a, size_t n){ trace::record (trace::kMemalign, n); return __libc_memalign (a, n); }
    int posix_memalign (void** out, size_t a, size_t n)
    {
        trace::record (trace::kMemalign, n);
        *out = __libc_memalign (a, n);
        return *out != nullptr ? 0 : ENOMEM;
    }
}

struct ArmScope
{
    ArmScope()  { trace::numEvents = 0; trace::dropped = 0; trace::armed = true; }
    ~ArmScope() { trace::armed = false; }
};

//==============================================================================
// Symbolisation (runs unarmed, after measurement)
static std::string symbolise (void* address)
{
    Dl_info info {};

    if (dladdr (address, &info) == 0 || info.dli_fname == nullptr)
        return "??";

    // return address points after the call; step back one byte for the call site line
    const auto offset = (uintptr_t) address - (uintptr_t) info.dli_fbase - 1;
    static std::map<std::pair<std::string, uintptr_t>, std::string> cache;
    const auto key = std::make_pair (std::string (info.dli_fname), offset);

    if (auto it = cache.find (key); it != cache.end())
        return it->second;

    char cmd[1024];
    std::snprintf (cmd, sizeof (cmd), "addr2line -C -f -e '%s' 0x%" PRIxPTR " 2>/dev/null", info.dli_fname, offset);
    std::string result;

    if (auto* pipe = popen (cmd, "r"))
    {
        char line[2048];
        std::string fn, loc;

        if (fgets (line, sizeof (line), pipe)) fn = line;
        if (fgets (line, sizeof (line), pipe)) loc = line;
        pclose (pipe);

        auto trim = [] (std::string s) { while (! s.empty() && (s.back() == '\n' || s.back() == '\r')) s.pop_back(); return s; };
        fn = trim (fn); loc = trim (loc);

        if (const auto pos = loc.find ("/modules/"); pos != std::string::npos)
            loc = loc.substr (pos + 9);

        if (fn.size() > 110)
            fn = fn.substr (0, 110) + "...";

        result = fn + " @ " + loc;
    }

    cache[key] = result;
    return result;
}

static bool isNoiseFrame (const std::string& s)
{
    return s.find ("trace::record") != std::string::npos
        || s.rfind ("malloc @", 0) == 0 || s.rfind ("calloc @", 0) == 0 || s.rfind ("realloc @", 0) == 0
        || s.rfind ("free @", 0) == 0 || s.rfind ("memalign @", 0) == 0 || s.rfind ("posix_memalign @", 0) == 0
        || s.rfind ("aligned_alloc @", 0) == 0
        || s.find ("operator new") != std::string::npos || s.find ("operator delete") != std::string::npos;
}

// Prints a summary of the recorded events grouped by the first 5 meaningful frames.
static void report (const char* label)
{
    std::map<std::string, int> groups;
    int counts[5] {};

    for (size_t i = 0; i < trace::numEvents; ++i)
    {
        const auto& e = trace::events[i];
        counts[e.kind]++;
        std::string key = std::string (trace::kindName[e.kind]) + " ";
        int used = 0;

        for (int f = 1; f < e.depth && used < 5; ++f)
        {
            const auto s = symbolise (e.frames[f]);

            if (isNoiseFrame (s))
                continue;

            key += "\n        <- " + s;
            ++used;
        }

        groups[key]++;
    }

    std::printf ("  [%s] malloc=%d calloc=%d realloc=%d memalign=%d free=%d dropped=%zu\n",
                 label, counts[trace::kMalloc], counts[trace::kCalloc], counts[trace::kRealloc],
                 counts[trace::kMemalign], counts[trace::kFree], trace::dropped);

    for (const auto& [k, n] : groups)
        std::printf ("    x%d %s\n", n, k.c_str());
}

//==============================================================================
// Synthetic processors
struct ProcBase : juce::AudioProcessor
{
    using AudioProcessor::AudioProcessor;
    const juce::String getName() const override { return "probe"; }
    double getTailLengthSeconds() const override { return 0.0; }
    bool hasEditor() const override { return false; }
    juce::AudioProcessorEditor* createEditor() override { return nullptr; }
    int getNumPrograms() override { return 1; }
    int getCurrentProgram() override { return 0; }
    void setCurrentProgram (int) override {}
    const juce::String getProgramName (int) override { return {}; }
    void changeProgramName (int, const juce::String&) override {}
    void getStateInformation (juce::MemoryBlock&) override {}
    void setStateInformation (const void*, int) override {}
    void prepareToPlay (double, int) override {}
    void releaseResources() override {}
};

// Audio gain node with N channels; optionally accepts MIDI and records what it saw.
struct GainNode final : ProcBase
{
    explicit GainNode (int channels, bool midi = false)
        : ProcBase (BusesProperties()
                        .withInput  ("in",  juce::AudioChannelSet::discreteChannels (channels), true)
                        .withOutput ("out", juce::AudioChannelSet::discreteChannels (channels), true)),
          wantsMidi (midi) {}

    bool acceptsMidi() const override { return wantsMidi; }
    bool producesMidi() const override { return wantsMidi; }

    void processBlock (juce::AudioBuffer<float>& b, juce::MidiBuffer& m) override
    {
        b.applyGain (0.5f);
        lastMidiCount = m.getNumEvents();

        if (recordBlocks && numBlocks < blocks.size())
        {
            auto& r = blocks[numBlocks++];
            r.frames = b.getNumSamples();
            r.pos = -1;

            if (auto* ph = getPlayHead())
                if (auto p = ph->getPosition())
                    if (auto t = p->getTimeInSamples())
                        r.pos = *t;

            r.nMidi = 0;

            for (const auto md : m)
                if (r.nMidi < (int) r.midi.size())
                    r.midi[(size_t) r.nMidi++] = { md.samplePosition, md.data[0], md.data[1] };
        }
    }

    struct Ev { int pos; uint8_t status, note; };
    struct Rec { int frames; int64_t pos; int nMidi; std::array<Ev, 16> midi; };

    bool wantsMidi;
    bool recordBlocks = false;
    std::array<Rec, 16> blocks {};
    size_t numBlocks = 0;
    int lastMidiCount = 0;
};

//==============================================================================
using Graph = juce::AudioProcessorGraph;
using IO = Graph::AudioGraphIOProcessor;

struct Rig
{
    Graph graph;
    Graph::Node::Ptr in, out, midiIn, midiOut;
    std::vector<GainNode*> gains;

    Rig (int channels, int prepared, int numGains, bool midi, bool midiFanOut = false)
    {
        constexpr auto none = Graph::UpdateKind::none;
        graph.setPlayConfigDetails (channels, channels, 48000.0, prepared);
        in  = graph.addNode (std::make_unique<IO> (IO::audioInputNode), {}, none);
        out = graph.addNode (std::make_unique<IO> (IO::audioOutputNode), {}, none);

        if (midi)
        {
            midiIn  = graph.addNode (std::make_unique<IO> (IO::midiInputNode), {}, none);
            midiOut = graph.addNode (std::make_unique<IO> (IO::midiOutputNode), {}, none);
        }

        Graph::Node::Ptr prev = in;

        for (int g = 0; g < numGains; ++g)
        {
            auto owner = std::make_unique<GainNode> (channels, midi);
            gains.push_back (owner.get());
            auto node = graph.addNode (std::move (owner), {}, none);

            if (midiFanOut)
            {
                // every gain node is fed from the same MIDI input and the same audio input,
                // outputs summed at the output node
                for (int c = 0; c < channels; ++c)
                {
                    graph.addConnection ({ { in->nodeID, c }, { node->nodeID, c } }, none);
                    graph.addConnection ({ { node->nodeID, c }, { out->nodeID, c } }, none);
                }

                graph.addConnection ({ { midiIn->nodeID, Graph::midiChannelIndex }, { node->nodeID, Graph::midiChannelIndex } }, none);
                continue;
            }

            for (int c = 0; c < channels; ++c)
                graph.addConnection ({ { prev->nodeID, c }, { node->nodeID, c } }, none);

            if (midi)
                graph.addConnection ({ { (g == 0 ? midiIn : prev)->nodeID, Graph::midiChannelIndex },
                                       { node->nodeID, Graph::midiChannelIndex } }, none);

            prev = node;
        }

        if (! midiFanOut)
        {
            for (int c = 0; c < channels; ++c)
                graph.addConnection ({ { prev->nodeID, c }, { out->nodeID, c } }, none);

            if (midi)
                graph.addConnection ({ { prev->nodeID, Graph::midiChannelIndex }, { midiOut->nodeID, Graph::midiChannelIndex } }, none);
        }

        graph.prepareToPlay (48000.0, prepared); // immediate rebuild on this (message) thread
    }
};

struct Feed
{
    juce::AudioBuffer<float> audio;
    juce::MidiBuffer midi;

    Feed (int channels, int maxFrames, int midiReserveBytes)
    {
        audio.setSize (channels, maxFrames);
        midi.ensureSize ((size_t) midiReserveBytes);
    }

    // Returns the duration of graph.processBlock only (MIDI preparation excluded).
    double run (Graph& g, int frames, int midiEvents = 0)
    {
        // A caller-owned buffer view (no allocation for < 32 channels).
        juce::AudioBuffer<float> view (audio.getArrayOfWritePointers(), audio.getNumChannels(), frames);

        for (int c = 0; c < view.getNumChannels(); ++c)
            std::fill_n (view.getWritePointer (c), frames, 0.25f);

        midi.clear();

        for (int i = 0; i < midiEvents && frames > 0; ++i)
        {
            const auto pos = (int) ((int64_t) i * frames / std::max (1, midiEvents));
            const uint8_t msg[3] { (uint8_t) ((i & 1) ? 0x80 : 0x90), (uint8_t) (36 + (i % 48)), 100 };
            midi.addEvent (msg, 3, pos);
        }

        const auto t0 = std::chrono::steady_clock::now();
        g.processBlock (view, midi);
        return std::chrono::duration<double, std::micro> (std::chrono::steady_clock::now() - t0).count();
    }
};

static void scenario (const char* label, int channels, int prepared, const std::vector<int>& warm,
                      const std::vector<int>& seq, int repeats, int midiEvents = 0,
                      bool midi = false, bool fanOut = false, int numGains = 1)
{
    Rig rig (channels, prepared, numGains, midi, fanOut);
    Feed feed (channels, 4096, 1 << 20);

    for (auto f : warm)
        feed.run (rig.graph, f, midiEvents);

    double worstUs = 0.0;
    {
        ArmScope arm;

        for (int r = 0; r < repeats; ++r)
            for (auto f : seq)
                worstUs = std::max (worstUs, feed.run (rig.graph, f, midiEvents));
    }

    std::printf ("\nSCENARIO %s: channels=%d prepared=%d warmup=%zu blocks seq=[", label, channels, prepared, warm.size());
    for (size_t i = 0; i < seq.size(); ++i) std::printf ("%s%d", i ? "," : "", seq[i]);
    std::printf ("] x%d midiEvents/block=%d midi=%d fanOut=%d worst_block_us=%.1f\n",
                 repeats, midiEvents, (int) midi, (int) fanOut, worstUs);
    report (label);
}

//==============================================================================
static void playheadAndMidiRebase()
{
    std::printf ("\nCHECK playhead + MIDI rebasing for one 600-frame call into a graph prepared for 256\n");

    struct FixedPlayHead final : juce::AudioPlayHead
    {
        juce::Optional<PositionInfo> getPosition() const override
        {
            PositionInfo info;
            info.setTimeInSamples (1000);
            info.setPpqPosition (2.0);
            info.setBpm (120.0);
            info.setIsPlaying (true);
            return info;
        }
    } playHead;

    Rig rig (2, 256, 1, true);
    rig.graph.setPlayHead (&playHead);
    rig.gains[0]->recordBlocks = true;

    juce::AudioBuffer<float> audio (2, 600);
    audio.clear();
    juce::MidiBuffer midi;
    const uint8_t on[3] { 0x90, 60, 100 }, off[3] { 0x80, 60, 0 }, on2[3] { 0x90, 62, 100 };
    // note-off and note-on of the same pitch on one sample, plus events at chunk edges
    midi.addEvent (on, 3, 0);
    midi.addEvent (off, 3, 255);
    midi.addEvent (on, 3, 255);
    midi.addEvent (on2, 3, 256);
    midi.addEvent (off, 3, 599);
    rig.graph.processBlock (audio, midi);

    for (size_t i = 0; i < rig.gains[0]->numBlocks; ++i)
    {
        const auto& r = rig.gains[0]->blocks[i];
        std::printf ("  sub-block %zu: frames=%d playhead_timeInSamples=%" PRId64 " midi:", i, r.frames, r.pos);
        for (int k = 0; k < r.nMidi; ++k)
            std::printf (" [%d %02X n%d]", r.midi[(size_t) k].pos, r.midi[(size_t) k].status, r.midi[(size_t) k].note);
        std::printf ("\n");
    }

    std::printf ("  graph MIDI output after call:");
    for (const auto md : midi)
        std::printf (" [%d %02X n%d]", md.samplePosition, md.data[0], md.data[1]);
    std::printf ("\n");
}

//==============================================================================
static void midiInsertCost()
{
    std::printf ("\nCHECK cost of MIDI events through the graph (midi in -> 1 MIDI node -> midi out), block 256, first call excluded\n");

    for (int n : { 100, 500, 2000, 8000, 20000 })
    {
        Rig rig (2, 256, 1, true);
        Feed feed (2, 4096, 1 << 22);
        feed.run (rig.graph, 256, n); // warm-up (grows buffers)
        double worst = 0.0, best = 1e30;

        for (int r = 0; r < 5; ++r)
        {
            const auto us = feed.run (rig.graph, 256, n);
            worst = std::max (worst, us);
            best = std::min (best, us);
        }

        std::printf ("  events=%6d  graph.processBlock best=%10.1f us worst=%10.1f us  node saw %d events, graph out %d events\n",
                     n, best, worst, rig.gains[0]->lastMidiCount, feed.midi.getNumEvents());
    }
}

//==============================================================================
int main (int argc, char** argv)
{
    // Prime backtrace() (it dlopens libgcc_s on first use) and juce singletons before arming.
    {
        void* f[4];
        backtrace (f, 4);
    }

    std::setvbuf (stdout, nullptr, _IOLBF, 0);
    juce::ScopedJuceInitialiser_GUI init; // creates the MessageManager; this thread is the message thread
    const std::string which = argc > 1 ? argv[1] : "all";
    const auto want = [&] (const char* s) { return which == "all" || which == s; };

    if (want ("alloc"))
    {
        const std::vector<int> warm (20, 256);
        scenario ("fixed-256",            2, 256, warm, { 256 }, 200);
        scenario ("alternating-256-127-1-128", 2, 256, warm, { 256, 127, 1, 128 }, 50);
        scenario ("odd-1-17-63-127-255-511",  2, 256, warm, { 1, 17, 63, 127, 255, 511 }, 20);
        scenario ("zero-interleaved",     2, 256, warm, { 256, 0 }, 20);
        scenario ("larger-600",           2, 256, warm, { 600 }, 20);
        scenario ("larger-2048",          2, 256, warm, { 2048 }, 10);
        scenario ("smaller-64-steady",    2, 256, { 256, 256, 64 }, { 64 }, 200);
        scenario ("same-size-as-prepared-but-first-call", 2, 256, {}, { 256 }, 1);
        scenario ("midi-dense-3000-first", 2, 256, {}, { 256 }, 1, 3000, true);
        scenario ("midi-dense-3000-steady", 2, 256, { 256, 256 }, { 256 }, 20, 3000, true);
        scenario ("midi-fanout-2-nodes",  2, 256, warm, { 256 }, 50, 4, true, true, 2);
        scenario ("midi-fanout-2-nodes-oversize-600", 2, 256, warm, { 600 }, 20, 4, true, true, 2);
        scenario ("channels-34",          34, 256, warm, { 256 }, 50);
    }

    if (want ("playhead"))
        playheadAndMidiRebase();

    if (want ("midicost"))
        midiInsertCost();

    std::fflush (stdout);
    return 0;
}
