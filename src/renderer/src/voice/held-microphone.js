/* global AudioWorkletProcessor, registerProcessor, sampleRate */

/**
 * Holds what the microphone hears while a conversation is still connecting,
 * so the person can start talking the moment they ask to, and nothing they
 * say in that time is lost.
 *
 * It sits between the microphone and the connection. Until it is told the
 * other side is ready it keeps the sound and passes on silence. Then it plays
 * what it kept, a little faster than life and with the pauses shortened, until
 * it has caught up with the present. From there on the microphone passes
 * straight through, sample for sample.
 *
 * This file runs on the audio thread and is loaded as it is, not bundled, so
 * it is plain JavaScript and imports nothing.
 */

/** The most that is kept. Anything older is dropped: a connection that slow has failed. */
const SECONDS_KEPT = 30
/** How much faster than life kept speech is played. Speech stays easy to follow well past this. */
const SPEED = 1.4
/** Kept before the first word, so its start is not clipped. */
const LEAD_IN_SECONDS = 0.3
/** A pause in kept speech is shortened to this. */
const PAUSE_SECONDS = 0.12
/** Sound this soon after speech still counts as speech: the ends of words are quiet. */
const HANGOVER_SECONDS = 0.06

/** Speech is played in pieces this long, each joined to the next over the length of the join. */
const PIECE_SECONDS = 0.03
const JOIN_SECONDS = 0.01
/** How far either side of the ideal place a join may move to find where the sound lines up. */
const SEARCH_SECONDS = 0.005

/** A block quieter than this is never speech, and one louder than the second is never a pause. */
const QUIETEST_SPEECH = 0.003
const LOUDEST_PAUSE = 0.02
/** Speech is this many times louder than the room. */
const ABOVE_THE_ROOM = 4
/** The room's own level is the quietest moment of the last few seconds. */
const ROOM_WINDOWS = 3

class HeldMicrophone extends AudioWorkletProcessor {
  constructor() {
    super()
    this.capacity = Math.round(sampleRate * SECONDS_KEPT)
    /** The sound kept, as a ring. `written` and `read` count samples since the start. */
    this.samples = new Float32Array(this.capacity)
    this.written = 0
    this.read = 0
    /** One mark per block of sound: 1 when it was a pause. Filled in once the block size is known. */
    this.pauses = new Uint8Array(0)
    this.block = 0

    this.holding = true
    this.catchingUp = false
    this.heardSpeech = false
    this.sinceSpeech = Number.POSITIVE_INFINITY

    // The room's level: the quietest block in each of the last few seconds.
    this.room = QUIETEST_SPEECH / ABOVE_THE_ROOM
    this.quietest = new Float32Array(ROOM_WINDOWS).fill(Number.POSITIVE_INFINITY)
    this.window = 0
    this.windowFilled = 0

    this.piece = Math.round(sampleRate * PIECE_SECONDS)
    this.join = Math.round(sampleRate * JOIN_SECONDS)
    this.search = Math.round(sampleRate * SEARCH_SECONDS)
    this.skip = Math.round(this.piece * (SPEED - 1))
    this.pause = Math.round(sampleRate * PAUSE_SECONDS)
    /**
     * How far the last skip fell short of the one asked for. The next one
     * makes it up: the best place to join tends to be the nearest, so without
     * this the sound would play slower than it should.
     */
    this.owed = 0
    /** What is needed ahead of the reader to play one more piece faster than life. */
    this.ahead = this.skip + 2 * this.search + this.piece

    /** Sound made ready but not yet played, since a piece is longer than a block. */
    this.ready = new Float32Array(this.piece)
    this.readyFrom = 0
    this.readyCount = 0
    this.near = new Float32Array(this.join)
    this.far = new Float32Array(this.join + 2 * this.search)

    this.port.onmessage = ({ data }) => {
      if (data !== "release" || !this.holding) return
      this.holding = false
      this.catchingUp = true
    }
  }

  /** Copies `length` kept samples starting at `from` into `target`. */
  copy(from, length, target, at = 0) {
    let index = from % this.capacity
    for (let i = 0; i < length; i++) {
      target[at + i] = this.samples[index]
      if (++index === this.capacity) index = 0
    }
  }

  /** Whether the block holding sample `at` was a pause. */
  isPause(at) {
    return this.pauses[Math.floor(at / this.block) % this.pauses.length] === 1
  }

  /** Keeps a block from the microphone and notes whether it was speech or a pause. */
  keep(input) {
    const size = input.length
    if (this.block === 0) {
      this.block = size
      this.pauses = new Uint8Array(Math.ceil(this.capacity / size))
    }
    let energy = 0
    let index = this.written % this.capacity
    for (let i = 0; i < size; i++) {
      const sample = input[i]
      this.samples[index] = sample
      energy += sample * sample
      if (++index === this.capacity) index = 0
    }
    const level = Math.sqrt(energy / size)

    if (level < this.quietest[this.window]) this.quietest[this.window] = level
    this.windowFilled += size
    if (this.windowFilled >= sampleRate) {
      this.windowFilled = 0
      this.room = Math.min(...this.quietest)
      this.window = (this.window + 1) % ROOM_WINDOWS
      this.quietest[this.window] = Number.POSITIVE_INFINITY
    }
    const threshold = Math.min(LOUDEST_PAUSE, Math.max(QUIETEST_SPEECH, this.room * ABOVE_THE_ROOM))
    if (level >= threshold) {
      this.sinceSpeech = 0
      this.heardSpeech = true
    } else {
      this.sinceSpeech += size
    }
    const pause = this.sinceSpeech > sampleRate * HANGOVER_SECONDS
    this.pauses[Math.floor(this.written / size) % this.pauses.length] = pause ? 1 : 0
    this.written += size

    // Never more than the ring can hold.
    if (this.written - this.read > this.capacity - size) this.read = this.written - this.capacity + size
  }

  /**
   * Makes the next piece ready: the sound at `to`, joined onto what was just
   * played so that no click is heard where the two meet.
   */
  joinTo(to) {
    this.copy(this.read, this.join, this.near)
    this.copy(to, this.piece, this.ready)
    for (let i = 0; i < this.join; i++) {
      const mix = i / this.join
      this.ready[i] = this.near[i] * (1 - mix) + this.ready[i] * mix
    }
    this.readyFrom = 0
    this.readyCount = this.piece
    this.read = to + this.piece
  }

  /**
   * Makes one more piece of kept sound ready to play, skipping ahead in it:
   * past most of a pause, or past a sliver of speech at a place where the
   * sound repeats, which is what makes it faster without changing its pitch.
   * Returns false once the reader is too close to the present to skip.
   */
  playFaster() {
    if (this.written - this.read < this.ahead) return false
    if (this.isPause(this.read)) {
      // Find where the pause ends.
      let end = (Math.floor(this.read / this.block) + 1) * this.block
      while (end < this.written && this.isPause(end)) end += this.block
      if (end >= this.written) {
        // Nothing but silence up to now: there is nothing left to catch up on.
        this.read = this.written - this.block
        return false
      }
      const resume = end - this.pause
      if (resume > this.read) {
        if (this.written - resume < this.piece) return false
        this.joinTo(resume)
        return true
      }
    }
    // The place this much further on where the sound best matches what would
    // have come next, so the join falls on a repeat of the same shape.
    const from = this.read + this.skip + this.owed - this.search
    this.copy(this.read, this.join, this.near)
    this.copy(from, this.far.length, this.far)
    let best = this.search
    let bestScore = Number.NEGATIVE_INFINITY
    for (let offset = 0; offset <= 2 * this.search; offset++) {
      let alike = 0
      let energy = 1e-9
      for (let i = 0; i < this.join; i += 2) {
        const sample = this.far[offset + i]
        alike += this.near[i] * sample
        energy += sample * sample
      }
      const score = alike / Math.sqrt(energy)
      if (score > bestScore) {
        bestScore = score
        best = offset
      }
    }
    this.owed = this.search - best
    this.joinTo(from + best)
    return true
  }

  process(inputs, outputs) {
    const input = inputs[0]?.[0]
    const output = outputs[0]?.[0]
    if (input === undefined || input.length === 0) return true
    this.keep(input)
    if (output === undefined) return true
    const size = output.length

    if (this.holding) {
      // Until someone speaks, only the last moment is worth keeping.
      if (!this.heardSpeech) {
        this.read = Math.max(this.read, this.written - Math.round(sampleRate * LEAD_IN_SECONDS))
      }
      return true
    }

    let filled = 0
    while (filled < size) {
      if (this.readyCount > 0) {
        const count = Math.min(size - filled, this.readyCount)
        output.set(this.ready.subarray(this.readyFrom, this.readyFrom + count), filled)
        this.readyFrom += count
        this.readyCount -= count
        filled += count
        continue
      }
      if (this.catchingUp) {
        if (this.playFaster()) continue
        this.catchingUp = false
      }
      // Caught up, give or take a moment. The moment goes at the next pause.
      const behind = this.written - this.read
      if (behind > size && this.isPause(this.read) && this.isPause(this.written - 1)) {
        this.read = this.written - size
      }
      const count = Math.min(size - filled, this.written - this.read)
      if (count <= 0) break
      this.copy(this.read, count, output, filled)
      this.read += count
      filled += count
    }
    return true
  }
}

registerProcessor("held-microphone", HeldMicrophone)
