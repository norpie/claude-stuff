package local.claude.app

import android.Manifest
import android.app.Activity
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Handler
import android.os.Looper
import android.util.Log
import app.tauri.PermissionState
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import com.k2fsa.sherpa.onnx.OfflineModelConfig
import com.k2fsa.sherpa.onnx.OfflineRecognizer
import com.k2fsa.sherpa.onnx.OfflineRecognizerConfig
import com.k2fsa.sherpa.onnx.OfflineTransducerModelConfig
import com.k2fsa.sherpa.onnx.WaveReader
import java.io.File
import java.util.concurrent.Executors

@InvokeArg
class StartArgs {
  lateinit var modelDir: String
}

/** The samples of one recording, as floats in -1..1 at 16 kHz. */
private class Samples {
  private var data = FloatArray(16000 * 30)
  var size = 0
    private set

  fun add(pcm: ShortArray, count: Int) {
    if (size + count > data.size) data = data.copyOf(maxOf(data.size * 2, size + count))
    for (i in 0 until count) data[size + i] = pcm[i] / 32768f
    size += count
  }

  fun addAll(floats: FloatArray) {
    if (size + floats.size > data.size) data = data.copyOf(size + floats.size)
    floats.copyInto(data, size)
    size += floats.size
  }

  fun toArray(): FloatArray = data.copyOf(size)
}

/** One recording: the microphone (or a test file) read on its own thread until stopped. */
private class Recording {
  val samples = Samples()
  @Volatile var stopped = false
  var thread: Thread? = null
}

/**
 * Records the microphone and turns the clip into text with sherpa-onnx's Parakeet model.
 * `start` asks for the microphone if needed and begins recording while the recognizer loads;
 * `stop` decodes and returns `{ text }`; `cancel` drops the clip; `release` frees the
 * recognizer, which is also freed [IDLE_MS] after its last use.
 */
@TauriPlugin(
  permissions = [Permission(strings = [Manifest.permission.RECORD_AUDIO], alias = "microphone")]
)
class DictationPlugin(private val activity: Activity) : Plugin(activity) {
  private val lock = Any()
  private var recording: Recording? = null

  /** Loading, decoding and freeing the recognizer run here one at a time, in the order asked. */
  private val model = Executors.newSingleThreadExecutor()
  private var recognizer: OfflineRecognizer? = null
  private var loadedFrom: String? = null
  private var modelDir: String? = null
  private val idle = Handler(Looper.getMainLooper())
  private val freeWhenIdle = Runnable {
    synchronized(lock) {
      if (recording == null) model.execute { free() }
    }
  }

  @Command
  fun start(invoke: Invoke) {
    if (getPermissionState(MIC) == PermissionState.GRANTED) {
      begin(invoke)
    } else {
      requestPermissionForAlias(MIC, invoke, "micAnswered")
    }
  }

  @PermissionCallback
  fun micAnswered(invoke: Invoke) {
    if (getPermissionState(MIC) == PermissionState.GRANTED) {
      begin(invoke)
    } else {
      invoke.reject("Microphone access was refused: allow it in Android's settings for Code Remote")
    }
  }

  private fun begin(invoke: Invoke) {
    val dir = invoke.parseArgs(StartArgs::class.java).modelDir
    val missing = MODEL_FILES.firstOrNull { !File(dir, it).isFile }
    if (missing != null) {
      invoke.reject("The speech model isn't installed ($missing is missing)")
      return
    }
    val test = File(activity.getExternalFilesDir(null), TEST_WAV)
    val clip = Recording()
    synchronized(lock) {
      if (recording != null) {
        invoke.reject("Already recording")
        return
      }
      idle.removeCallbacks(freeWhenIdle)
      if (test.isFile) {
        Log.i(TAG, "dictation: reading ${test.path} instead of the microphone")
        val wave = try {
          WaveReader.readWave(test.path)
        } catch (e: Exception) {
          invoke.reject("Couldn't read the test file: $e")
          return
        }
        if (wave.sampleRate != RATE) {
          invoke.reject("The test file is ${wave.sampleRate} Hz; it must be $RATE Hz")
          return
        }
        clip.samples.addAll(wave.samples)
      } else {
        val record = try {
          openMicrophone()
        } catch (e: Exception) {
          Log.w(TAG, "dictation: couldn't open the microphone", e)
          invoke.reject("Couldn't start the microphone: $e")
          return
        }
        clip.thread = Thread({ readMicrophone(record, clip) }, "dictation-record").also { it.start() }
      }
      recording = clip
      modelDir = dir
      model.execute {
        try {
          load(dir)
        } catch (e: Throwable) {
          Log.w(TAG, "dictation: couldn't load the recognizer", e)
        }
      }
    }
    invoke.resolve()
  }

  @Command
  fun stop(invoke: Invoke) {
    val clip = synchronized(lock) { recording.also { recording = null } }
    if (clip == null) {
      invoke.reject("Not recording")
      return
    }
    clip.stopped = true
    model.execute {
      try {
        clip.thread?.join()
        val text = decode(clip.samples.toArray())
        invoke.resolve(JSObject().put("text", text))
      } catch (e: Throwable) {
        Log.w(TAG, "dictation: transcription failed", e)
        invoke.reject("Transcription failed: $e")
      } finally {
        scheduleFree()
      }
    }
  }

  @Command
  fun cancel(invoke: Invoke) {
    val clip = synchronized(lock) { recording.also { recording = null } }
    clip?.stopped = true
    scheduleFree()
    invoke.resolve()
  }

  @Command
  fun release(invoke: Invoke) {
    synchronized(lock) {
      recording?.stopped = true
      recording = null
      idle.removeCallbacks(freeWhenIdle)
    }
    model.execute {
      free()
      invoke.resolve()
    }
  }

  private fun scheduleFree() {
    idle.removeCallbacks(freeWhenIdle)
    idle.postDelayed(freeWhenIdle, IDLE_MS)
  }

  private fun openMicrophone(): AudioRecord {
    val minimum = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
    val record = AudioRecord(
      MediaRecorder.AudioSource.VOICE_RECOGNITION,
      RATE,
      AudioFormat.CHANNEL_IN_MONO,
      AudioFormat.ENCODING_PCM_16BIT,
      maxOf(minimum, RATE * 2),
    )
    if (record.state != AudioRecord.STATE_INITIALIZED) {
      record.release()
      throw IllegalStateException("the microphone is busy or unavailable")
    }
    record.startRecording()
    return record
  }

  /** Reads until stopped or [MAX_SAMPLES] are held; a clip that long stops there by itself. */
  private fun readMicrophone(record: AudioRecord, clip: Recording) {
    val pcm = ShortArray(RATE / 10)
    try {
      while (!clip.stopped && clip.samples.size < MAX_SAMPLES) {
        val n = record.read(pcm, 0, pcm.size)
        if (n < 0) {
          Log.w(TAG, "dictation: microphone read failed: $n")
          break
        }
        clip.samples.add(pcm, n)
      }
    } finally {
      record.stop()
      record.release()
    }
  }

  /** On the [model] thread. */
  private fun load(dir: String): OfflineRecognizer {
    recognizer?.let { if (loadedFrom == dir) return it }
    free()
    val started = System.currentTimeMillis()
    val config = OfflineRecognizerConfig(
      modelConfig = OfflineModelConfig(
        transducer = OfflineTransducerModelConfig(
          encoder = "$dir/encoder.int8.onnx",
          decoder = "$dir/decoder.int8.onnx",
          joiner = "$dir/joiner.int8.onnx",
        ),
        tokens = "$dir/tokens.txt",
        numThreads = 4,
        modelType = "nemo_transducer",
      ),
      decodingMethod = "greedy_search",
    )
    val loaded = OfflineRecognizer(null, config)
    Log.i(TAG, "dictation: recognizer loaded in ${System.currentTimeMillis() - started} ms")
    recognizer = loaded
    loadedFrom = dir
    return loaded
  }

  /** On the [model] thread. */
  private fun decode(samples: FloatArray): String {
    val dir = modelDir ?: throw IllegalStateException("no model folder")
    val started = System.currentTimeMillis()
    val loaded = load(dir)
    val stream = loaded.createStream()
    try {
      stream.acceptWaveform(samples, RATE)
      loaded.decode(stream)
      val text = loaded.getResult(stream).text.trim()
      Log.i(TAG, "dictation: ${samples.size / RATE} s decoded in ${System.currentTimeMillis() - started} ms")
      return text
    } finally {
      stream.release()
    }
  }

  /** On the [model] thread. */
  private fun free() {
    recognizer?.release()
    recognizer = null
    loadedFrom = null
  }

  private companion object {
    const val TAG = "claude-app"
    const val MIC = "microphone"
    const val RATE = 16000
    const val MAX_SAMPLES = RATE * 60 * 5
    const val IDLE_MS = 2 * 60 * 1000L
    const val TEST_WAV = "dictation-test.wav"
    val MODEL_FILES = listOf("encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt")
  }
}
