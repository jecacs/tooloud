#include <juce_audio_processors_headless/juce_audio_processors_headless.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <iostream>
#include <stdexcept>
#include <vector>

#if defined (GRAPH_PROBE_TRACE_HEAP)
struct HeapCalls
{
    int frames = 0;
    size_t mallocCalls = 0, callocCalls = 0, reallocCalls = 0;
};

static thread_local HeapCalls* activeHeapCalls = nullptr;

// GNU --wrap intercepts references from linked objects, not allocator calls
// inside shared libraries. This counts calls, not successful allocations or bytes.
extern "C"
{
    void* __real_malloc (size_t) noexcept;
    void* __real_calloc (size_t, size_t) noexcept;
    void* __real_realloc (void*, size_t) noexcept;

    void* __wrap_malloc (size_t bytes) noexcept
    {
        if (activeHeapCalls != nullptr)
            ++activeHeapCalls->mallocCalls;
        return __real_malloc (bytes);
    }

    void* __wrap_calloc (size_t count, size_t bytes) noexcept
    {
        if (activeHeapCalls != nullptr)
            ++activeHeapCalls->callocCalls;
        return __real_calloc (count, bytes);
    }

    void* __wrap_realloc (void* pointer, size_t bytes) noexcept
    {
        if (activeHeapCalls != nullptr)
            ++activeHeapCalls->reallocCalls;
        return __real_realloc (pointer, bytes);
    }
}

struct ScopedHeapTrace
{
    explicit ScopedHeapTrace (HeapCalls& calls) noexcept { activeHeapCalls = &calls; }
    ~ScopedHeapTrace() { activeHeapCalls = nullptr; }
};
#endif

// Offline source-level experiment. No devices, external plugins or files are opened.
class DelayProcessor final : public juce::AudioProcessor
{
public:
    DelayProcessor() : AudioProcessor (BusesProperties()
        .withInput ("Input", juce::AudioChannelSet::mono(), true)
        .withOutput ("Output", juce::AudioChannelSet::mono(), true)) {}

    void setDelay (int samples)
    {
        delay = samples;
        setLatencySamples (samples);
    }

    void prepareToPlay (double, int) override
    {
        ring.assign (static_cast<size_t> (std::max (delay, 1)), 0.0f);
        cursor = 0;
    }

    void releaseResources() override {}

    void processBlock (juce::AudioBuffer<float>& buffer, juce::MidiBuffer&) override
    {
        if (delay == 0)
            return;

        auto* samples = buffer.getWritePointer (0);
        for (int i = 0; i < buffer.getNumSamples(); ++i)
        {
            const auto input = samples[i];
            samples[i] = ring[cursor];
            ring[cursor] = input;
            cursor = (cursor + 1) % ring.size();
        }
    }

    const juce::String getName() const override { return "Synthetic delay"; }
    bool acceptsMidi() const override { return false; }
    bool producesMidi() const override { return false; }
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

private:
    int delay = 0;
    size_t cursor = 0;
    std::vector<float> ring;
};

class BlockObserver final : public juce::AudioProcessor
{
public:
    struct Observation
    {
        int frames = 0;
        juce::Optional<int64_t> position;
    };

    BlockObserver() : AudioProcessor (BusesProperties()
        .withInput ("Input", juce::AudioChannelSet::mono(), true)
        .withOutput ("Output", juce::AudioChannelSet::mono(), true)) {}

    void prepareToPlay (double, int) override { count = 0; }
    void releaseResources() override {}
    void processBlock (juce::AudioBuffer<float>& buffer, juce::MidiBuffer&) override
    {
        if (count < observations.size())
        {
            auto& observation = observations[count];
            observation = {buffer.getNumSamples(), {}};
            if (const auto* playhead = getPlayHead())
                if (const auto position = playhead->getPosition())
                    observation.position = position->getTimeInSamples();
        }
        ++count;
    }

    const juce::String getName() const override { return "Synthetic block observer"; }
    bool acceptsMidi() const override { return false; }
    bool producesMidi() const override { return false; }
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

    // Prepared storage keeps the observation itself free of callback allocations.
    std::array<Observation, 600> observations;
    size_t count = 0;
};

static void require (bool condition, const char* message)
{
    if (! condition)
        throw std::runtime_error (message);
}

static void runAtBlockSize (int blockSize)
{
    using Graph = juce::AudioProcessorGraph;
    using IO = Graph::AudioGraphIOProcessor;
    constexpr auto noUpdate = Graph::UpdateKind::none;
    Graph graph;
    graph.setPlayConfigDetails (1, 1, 48000.0, blockSize);
    graph.setNonRealtime (true);

    const auto input = graph.addNode (std::make_unique<IO> (IO::audioInputNode), {}, noUpdate);
    const auto output = graph.addNode (std::make_unique<IO> (IO::audioOutputNode), {}, noUpdate);
    auto delayOwner = std::make_unique<DelayProcessor>();
    auto* delay = delayOwner.get();
    const auto effect = graph.addNode (std::move (delayOwner), {}, noUpdate);
    require (input && output && effect, "could not add nodes");
    require (graph.addConnection ({{input->nodeID, 0}, {output->nodeID, 0}}, noUpdate), "dry connection failed");
    require (graph.addConnection ({{input->nodeID, 0}, {effect->nodeID, 0}}, noUpdate), "effect input failed");
    require (graph.addConnection ({{effect->nodeID, 0}, {output->nodeID, 0}}, noUpdate), "effect output failed");

    // Impulses include both sides of several block boundaries. Every run starts
    // after processing was released, with cleared processor state and a rebuilt graph.
    const std::vector<int> impulses {0, 63, 64, 65, 255, 256, 257, 1003};
    constexpr int frames = 4096;
    const std::vector<int> delays {0, 37, 512, 777, 0};
    for (size_t pass = 0; pass < delays.size(); ++pass)
    {
        const auto latency = delays[pass];
        delay->setDelay (latency);
        graph.prepareToPlay (48000.0, blockSize);
        graph.rebuild();
        require (graph.getLatencySamples() == latency, "graph reported wrong latency");

        juce::AudioBuffer<float> buffer (1, blockSize);
        juce::MidiBuffer midi;
        std::vector<float> actual (frames), expected (frames, 0.0f);
        for (const auto impulse : impulses)
            expected[static_cast<size_t> (impulse + latency)] = 0.5f;

        for (int start = 0; start < frames; start += blockSize)
        {
            const auto count = std::min (blockSize, frames - start);
            buffer.setSize (1, count, false, false, true);
            buffer.clear();
            for (const auto impulse : impulses)
                if (impulse >= start && impulse < start + count)
                    buffer.setSample (0, impulse - start, 0.25f);

            midi.clear();
            graph.processBlock (buffer, midi);
            std::copy_n (buffer.getReadPointer (0), count, actual.begin() + start);
        }

        double maximumError = 0.0;
        for (int i = 0; i < frames; ++i)
        {
            require (std::isfinite (actual[i]), "graph output was not finite");
            maximumError = std::max (maximumError, std::abs (static_cast<double> (actual[i] - expected[i])));
        }

        std::cout << "block=" << blockSize << " delay=" << latency
                  << " pass=" << pass + 1 << " graph_latency=" << graph.getLatencySamples()
                  << " max_error=" << maximumError << '\n';
        require (maximumError == 0.0, "parallel paths did not align exactly");
        graph.releaseResources();
    }
}

static void runPlayheadSplitProbe()
{
    using Graph = juce::AudioProcessorGraph;
    using IO = Graph::AudioGraphIOProcessor;
    constexpr auto noUpdate = Graph::UpdateKind::none;
    constexpr int preparedFrames = 256, totalFrames = 600;
    constexpr int64_t firstFrame = 1000;
    struct Playhead final : juce::AudioPlayHead
    {
        int64_t frame = firstFrame;
        juce::Optional<PositionInfo> getPosition() const override
        {
            PositionInfo position;
            position.setTimeInSamples (frame);
            return position;
        }
    };

    for (const auto manuallySplit : {false, true})
    {
        Playhead playhead;
        Graph graph;
        graph.setPlayConfigDetails (1, 1, 48000.0, preparedFrames);
        graph.setNonRealtime (true);
        graph.setPlayHead (&playhead);
        const auto input = graph.addNode (std::make_unique<IO> (IO::audioInputNode), {}, noUpdate);
        const auto output = graph.addNode (std::make_unique<IO> (IO::audioOutputNode), {}, noUpdate);
        auto observerOwner = std::make_unique<BlockObserver>();
        auto* observer = observerOwner.get();
        const auto effect = graph.addNode (std::move (observerOwner), {}, noUpdate);
        require (input && output && effect, "could not add playhead probe nodes");
        require (graph.addConnection ({{input->nodeID, 0}, {effect->nodeID, 0}}, noUpdate), "observer input failed");
        require (graph.addConnection ({{effect->nodeID, 0}, {output->nodeID, 0}}, noUpdate), "observer output failed");
        graph.prepareToPlay (48000.0, preparedFrames);
        graph.rebuild();

        juce::AudioBuffer<float> buffer (1, totalFrames);
        for (int i = 0; i < totalFrames; ++i)
            buffer.setSample (0, i, static_cast<float> (i) / 1024.0f);
        juce::MidiBuffer midi;
#if defined (GRAPH_PROBE_TRACE_HEAP)
        std::array<HeapCalls, 3> heapCalls;
        size_t callerCalls = 0;
#endif
        for (int start = 0; start < totalFrames;)
        {
            const auto count = manuallySplit ? std::min (preparedFrames, totalFrames - start) : totalFrames;
            juce::AudioBuffer<float> chunk (buffer.getArrayOfWritePointers(), 1, start, count);
            playhead.frame = firstFrame + start;
            midi.clear();
            {
#if defined (GRAPH_PROBE_TRACE_HEAP)
                auto& calls = heapCalls[callerCalls++];
                calls.frames = count;
                const ScopedHeapTrace trace (calls);
#endif
                graph.processBlock (chunk, midi);
            }
            start += count;
        }

        require (observer->count <= observer->observations.size(), "block observation capacity exceeded");
        std::cout << "playhead mode=" << (manuallySplit ? "caller-split" : "graph-split")
                  << " prepared_frames=" << preparedFrames << " total_frames=" << totalFrames;
        for (size_t i = 0; i < observer->count; ++i)
        {
            const auto& observation = observer->observations[i];
            std::cout << " [frames=" << observation.frames << " position=";
            if (observation.position.hasValue())
                std::cout << *observation.position;
            else
                std::cout << "unset";
            std::cout << ']';
        }
        std::cout << '\n';
#if defined (GRAPH_PROBE_TRACE_HEAP)
        for (size_t i = 0; i < callerCalls; ++i)
        {
            const auto& calls = heapCalls[i];
            std::cout << "heap mode=" << (manuallySplit ? "caller-split" : "graph-split")
                      << " caller_frames=" << calls.frames
                      << " malloc_calls=" << calls.mallocCalls << " calloc_calls=" << calls.callocCalls
                      << " realloc_calls=" << calls.reallocCalls << '\n';
        }
#endif

        // Graph-internal values are observations, not a required defective behavior.
        if (manuallySplit)
        {
            require (observer->count == 3, "caller split produced wrong block count");
            for (size_t i = 0; i < observer->count; ++i)
            {
                const auto& observation = observer->observations[i];
                require (observation.frames == (i == 2 ? 88 : preparedFrames), "caller split produced wrong block size");
                require (observation.position.hasValue()
                         && *observation.position == firstFrame + static_cast<int64_t> (i) * preparedFrames,
                         "caller split produced wrong playhead position");
            }
        }
        for (int i = 0; i < totalFrames; ++i)
            require (buffer.getSample (0, i) == static_cast<float> (i) / 1024.0f, "observer changed audio");
        graph.releaseResources();
    }
    std::cout << "PASS caller-split playhead control; graph-split values observational\n";
}

int main()
{
    juce::ScopedJuceInitialiser_GUI initialiseMessages;
    try
    {
        std::cout << "JUCE " << JUCE_MAJOR_VERSION << '.' << JUCE_MINOR_VERSION
                  << '.' << JUCE_BUILDNUMBER << " offline mono PDC impulse probe\n";
        for (const auto blockSize : {64, 127, 256, 1024})
            runAtBlockSize (blockSize);
        std::cout << "PASS 20 runs; 4096 frames each; exact summed impulses\n";
#if defined (GRAPH_PROBE_TRACE_HEAP)
        std::cout << "heap_trace scope=playhead-comparison processBlock-only current-thread; "
                     "wrapped malloc/calloc/realloc calls from linked objects; no warmup; counts observational\n";
#endif
        runPlayheadSplitProbe();
        return 0;
    }
    catch (const std::exception& error)
    {
        std::cerr << "FAIL " << error.what() << '\n';
        return 1;
    }
}
