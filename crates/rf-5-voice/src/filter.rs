//! Four-pole CEM3320 low-pass candidate with a bounded five-chip population.
//!
//! The reference voice wires the four independent cells as cascaded low-pass
//! stages and returns the fourth output through the chip's resonance VCA. This
//! model preserves that topology and evaluates it at the voice oversampling
//! rate. Published control-scale, resonance-transconductance, output-swing and
//! passband-distortion limits bound one deterministic profile per voice card.

const STAGE_COUNT: usize = 4;
const MAXIMUM_NORMALIZED_CUTOFF: f32 = 0.45;
const THERMAL_NOISE_LEVEL_VOLTS: f32 = 4.0e-7;
const NOMINAL_POLE_SENSITIVITY_MV_PER_DECADE: f32 = 60.0;
const SERVICE_FILTER_REFERENCE_HZ: f32 = 440.0;
const SERVICE_FILTER_REFERENCE_LOG2_HZ: f32 = 8.781_36;
const FILTER_WARMUP_UPDATE_RATE_HZ: f32 = 10.0;
const TYPICAL_FILTER_WARMUP_DRIFT_RATIO: f32 = 0.005;
const MAXIMUM_FILTER_WARMUP_DRIFT_RATIO: f32 = 0.015;
const FILTER_WARMUP_TARGETS: [f32; 5] = [-0.82, 0.47, -0.31, 0.73, -0.58];
const FILTER_WARMUP_TIME_CONSTANT_SECONDS: [f32; 5] = [210.0, 330.0, 270.0, 390.0, 240.0];

// SD431 populates all four pole capacitors with 150 pF polystyrene parts. The
// 100 kohm feedback resistor sees the CEM3320 buffer's nominal 1 megohm output
// impedance in parallel, producing 90.909 kohm: effectively unity against the
// populated 91 kohm interstage coupling resistors.
#[cfg(test)]
const POLE_CAPACITANCE_FARADS: f32 = 150.0e-12;
const CELL_FEEDBACK_OHMS: f32 = 100_000.0;
const BUFFER_OUTPUT_IMPEDANCE_OHMS: f32 = 1_000_000.0;
const INTERSTAGE_COUPLING_OHMS: f32 = 91_000.0;

// Filter Resonance is a 0-10 V common S/H destination and reaches the CEM3320
// current input through R4414's 200 kohm. The data-sheet graph is represented
// by a saturating rational law fixed by its 1 mmho-at-100 uA typical point and
// 2.2 mmho maximum-Gm line. Unlike the former exponential, that law also stays
// within the read uncertainty of Figure 6's modified-linear trace.
const RESONANCE_CONTROL_RESISTOR_OHMS: f32 = 200_000.0;
const RESONANCE_GM_REFERENCE_AMPS: f32 = 100.0e-6;
const RESONANCE_GM_AT_REFERENCE_MHOS: f32 = 1.0e-3;
const RESONANCE_GM_LIMIT_MHOS: f32 = 2.2e-3;
const RESONANCE_GM_HALF_SATURATION_AMPS: f32 =
    RESONANCE_GM_REFERENCE_AMPS * (RESONANCE_GM_LIMIT_MHOS / RESONANCE_GM_AT_REFERENCE_MHOS - 1.0);
#[cfg(test)]
const FOUR_POLE_OSCILLATION_FEEDBACK: f32 = 4.0;
const FEEDBACK_SOLVER_ITERATIONS: usize = 3;
/// How much of the loop may be left unsolved before the bracketed solver
/// takes over.
///
/// Where Newton closes the loop it closes it to well under a microvolt, and
/// where it does not it leaves volts, so anything between the two picks the
/// same samples. A millivolt is three orders of magnitude clear of the
/// converging side, which keeps every sample Newton already solves on
/// exactly the bits it had.
const UNCLOSED_LOOP_VOLTS: f32 = 1.0e-3;
/// Enough safeguarded steps to bring the rails together on an f32 root.
///
/// The loop leaves as soon as the bracket is down to the last f32 steps,
/// so this is a ceiling rather than a cost: high enough that a bisection of
/// the whole rail-to-rail span would still arrive, while Newton's steps,
/// taken whenever they land inside the bracket, normally arrive well before
/// it.
const BRACKETED_SOLVER_ITERATIONS: usize = 48;

// SD431 does not connect OUT D directly to Q IN. C4164 AC-couples the final
// pole into a 68 kohm load, U474 applies a non-inverting gain of 3.4, and
// R4416 returns that signal to pin 8. The pin is loaded both by the CEM3320's
// published 2.7-4.5 kohm input impedance and by R4415/C4145. Keeping both
// capacitor memories makes the resonance return disappear at DC and recover
// the populated audio-band loop gain without a service-normalized constant.
const OUTPUT_COUPLING_CAPACITANCE_FARADS: f32 = 2.2e-6;
const OUTPUT_COUPLING_LOAD_OHMS: f32 = 68_000.0;
const OUTPUT_BUFFER_FEEDBACK_OHMS: f32 = 240_000.0;
const OUTPUT_BUFFER_GROUND_OHMS: f32 = 100_000.0;
#[cfg(test)]
const OUTPUT_BUFFER_SWING_MINIMUM_VOLTS: f32 = 12.0;
#[cfg(test)]
const OUTPUT_BUFFER_SWING_TYPICAL_VOLTS: f32 = 13.5;
#[cfg(test)]
const OUTPUT_BUFFER_SLEW_MINIMUM_VOLTS_PER_SECOND: f32 = 8.0e6;
#[cfg(test)]
const OUTPUT_BUFFER_SLEW_TYPICAL_VOLTS_PER_SECOND: f32 = 13.0e6;
#[cfg(not(feature = "fast-math"))]
const OUTPUT_BUFFER_SOFT_KNEE_ORDER: usize = 32;
#[cfg(test)]
const FINAL_VCA_INPUT_OHMS: f32 = 20_000.0;
const RESONANCE_RETURN_OHMS: f32 = 51_000.0;
const RESONANCE_SHUNT_OHMS: f32 = 3_000.0;
const RESONANCE_SHUNT_CAPACITANCE_FARADS: f32 = 10.0e-6;
#[cfg(test)]
const RESONANCE_INPUT_MINIMUM_OHMS: f32 = 2_700.0;
#[cfg(test)]
const RESONANCE_INPUT_MAXIMUM_OHMS: f32 = 4_500.0;

// Each cell's summing input sits one diode (0.65 V) above ground and its
// buffer rests where the input currents equal the chip's internal I_REF
// (45-85 uA, 63 uA typical). The signal swing window, Vcc - 3 V wide, is
// centred at the data sheet's 0.46 Vcc. SD431 feeds IN A through R4367 100k
// from the noise buffer (0 V DC) besides its 100k feedback; IN B-D each add
// their 91k coupling resistor from the previous output and a 240k bias
// resistor to -15 V (R4412, R4408, R4454). Their quiescent outputs therefore
// alternate around the window centre and every cell clips asymmetrically.
const CELL_INPUT_DIODE_VOLTS: f32 = 0.65;
const CELL_WINDOW_CENTRE_VOLTS: f32 = 0.46 * 15.0;
const CELL_BIAS_RAIL_VOLTS: f32 = -15.0;
const CELL_BIAS_OHMS: f32 = 240_000.0;
const FIRST_CELL_NOISE_INPUT_OHMS: f32 = 100_000.0;

#[derive(Clone, Copy, Debug, Default)]
struct CellOperatingPoint {
    offset_volts: f32,
    rest_output_volts: f32,
    // Signal-independent parts of `cell_output_at`, fixed per chip.
    knee_offset: f32,
    even_rest_term: f32,
    linear_offset: bool,
}

fn cell_operating_points(profile: FilterProfile) -> [CellOperatingPoint; STAGE_COUNT] {
    let mut points = [CellOperatingPoint::default(); STAGE_COUNT];
    let mut previous_output = 0.0;
    for (index, point) in points.iter_mut().enumerate() {
        // I_REF = I_feedback + I_coupling + I_bias (currents into the input).
        let external_amps = if index == 0 {
            (0.0 - CELL_INPUT_DIODE_VOLTS) / FIRST_CELL_NOISE_INPUT_OHMS
        } else {
            (previous_output - CELL_INPUT_DIODE_VOLTS) / INTERSTAGE_COUPLING_OHMS
                + (CELL_BIAS_RAIL_VOLTS - CELL_INPUT_DIODE_VOLTS) / CELL_BIAS_OHMS
        };
        let output = CELL_INPUT_DIODE_VOLTS
            + (profile.reference_current_amps - external_amps) * CELL_FEEDBACK_OHMS;
        point.offset_volts = output - CELL_WINDOW_CENTRE_VOLTS;
        point.rest_output_volts = cell_output(point.offset_volts, profile);
        let normalized_offset = point.offset_volts / output_ceiling(profile);
        point.knee_offset = sixteenth_power(normalized_offset);
        point.even_rest_term = 2.0
            * cell_even_coefficient(profile)
            * point.offset_volts
            * sixteenth_knee_root(point.knee_offset);
        point.linear_offset = normalized_offset.abs() < 0.5;
        previous_output = output;
    }
    points
}

// Audio entering, crossing and leaving the four cells is expressed in circuit
// volts. The published 10-14 Vpp output population therefore bounds the
// nonlinear cells directly, without a hidden normalized-unit conversion.
const SPECIFIED_SIGNAL_FRACTION_OF_CLIP: f32 = 0.707_106_77;
const CELL_SECOND_HARMONIC_SHARE: f32 = 1.0 / STAGE_COUNT as f32;

#[derive(Clone, Copy, Debug)]
struct FilterProfile {
    pole_sensitivity_mv_per_decade: f32,
    resonance_gm_ratio: f32,
    resonance_input_ohms: f32,
    output_buffer_swing_volts: f32,
    output_buffer_slew_volts_per_second: f32,
    output_clip_vpp: f32,
    passband_second_harmonic: f32,
    reference_current_amps: f32,
}

// Deterministic validation population. Every entry stays within the CEM3320
// data-sheet limits: 57.5-62.5 mV/decade, 0.8-1.2 resonance Gm ratio,
// 2.7-4.5 kohm Q-input impedance, 12-13.5 V U474 swing and 10-14 Vpp filter
// clipping. Q-input and Gm tolerances are paired so the populated voice still
// meets the service-manual oscillation window without renormalizing any chip.
const FILTER_PROFILES: [FilterProfile; 5] = [
    FilterProfile {
        pole_sensitivity_mv_per_decade: 58.0,
        resonance_gm_ratio: 0.82,
        resonance_input_ohms: 3_600.0,
        output_buffer_swing_volts: 12.2,
        output_buffer_slew_volts_per_second: 8.4e6,
        output_clip_vpp: 11.0,
        passband_second_harmonic: 0.0014,
        reference_current_amps: 55.0e-6,
    },
    FilterProfile {
        pole_sensitivity_mv_per_decade: 59.1,
        resonance_gm_ratio: 0.95,
        resonance_input_ohms: 2_700.0,
        output_buffer_swing_volts: 13.1,
        output_buffer_slew_volts_per_second: 10.1e6,
        output_clip_vpp: 12.6,
        passband_second_harmonic: 0.0021,
        reference_current_amps: 70.0e-6,
    },
    FilterProfile {
        pole_sensitivity_mv_per_decade: 60.0,
        resonance_gm_ratio: 0.87,
        resonance_input_ohms: 3_300.0,
        output_buffer_swing_volts: 12.8,
        output_buffer_slew_volts_per_second: 11.2e6,
        output_clip_vpp: 12.0,
        passband_second_harmonic: 0.0018,
        reference_current_amps: 60.0e-6,
    },
    FilterProfile {
        pole_sensitivity_mv_per_decade: 61.2,
        resonance_gm_ratio: 0.84,
        resonance_input_ohms: 3_600.0,
        output_buffer_swing_volts: 13.4,
        output_buffer_slew_volts_per_second: 12.9e6,
        output_clip_vpp: 13.4,
        passband_second_harmonic: 0.0028,
        reference_current_amps: 74.0e-6,
    },
    FilterProfile {
        pole_sensitivity_mv_per_decade: 62.2,
        resonance_gm_ratio: 0.96,
        resonance_input_ohms: 2_700.0,
        output_buffer_swing_volts: 12.5,
        output_buffer_slew_volts_per_second: 9.3e6,
        output_clip_vpp: 10.5,
        passband_second_harmonic: 0.0011,
        reference_current_amps: 66.0e-6,
    },
];

#[derive(Clone, Copy, Debug, Default)]
struct TptStage {
    state: f32,
}

impl TptStage {
    fn next(
        &mut self,
        input: f32,
        coefficient: f32,
        profile: FilterProfile,
        point: CellOperatingPoint,
    ) -> f32 {
        let delta = (input - self.state) * coefficient;
        let output = delta + self.state;
        self.state = output + delta;
        cell_output_at(output, profile, point)
    }

    fn predict(
        self,
        input: f32,
        coefficient: f32,
        profile: FilterProfile,
        point: CellOperatingPoint,
    ) -> (f32, f32) {
        let output = (input - self.state) * coefficient + self.state;
        let shaping_slope = cell_output_with_slope(output + point.offset_volts, profile).1;
        (
            cell_output_at(output, profile, point),
            coefficient * shaping_slope,
        )
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct TptMemory {
    state: f32,
}

#[derive(Clone, Copy, Debug, Default)]
struct OutputBuffer {
    voltage: f32,
}

impl OutputBuffer {
    fn predict(self, input: f32, sample_rate: f32, profile: FilterProfile) -> (f32, f32) {
        let (target, target_slope) = output_buffer_with_slope(input, profile);
        let maximum_step = profile.output_buffer_slew_volts_per_second / sample_rate.max(1.0);
        let delta = target - self.voltage;
        if delta.abs() <= maximum_step {
            (target, target_slope)
        } else {
            (self.voltage + delta.signum() * maximum_step, 0.0)
        }
    }

    fn next(&mut self, input: f32, sample_rate: f32, profile: FilterProfile) -> f32 {
        let target = output_buffer_target(input, profile);
        let maximum_step = profile.output_buffer_slew_volts_per_second / sample_rate.max(1.0);
        let delta = target - self.voltage;
        let output = if delta.abs() <= maximum_step {
            target
        } else {
            self.voltage + delta.signum() * maximum_step
        };
        self.voltage = output;
        output
    }
}

impl TptMemory {
    fn predict(self, input: f32, coefficient: f32) -> (f32, f32) {
        ((input - self.state) * coefficient + self.state, coefficient)
    }

    fn next(&mut self, input: f32, coefficient: f32) -> f32 {
        let delta = (input - self.state) * coefficient;
        let output = delta + self.state;
        self.state = output + delta;
        output
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct ResonanceReturn {
    output_coupling: TptMemory,
    output_buffer: OutputBuffer,
    input_shunt: TptMemory,
}

#[derive(Clone, Copy, Debug)]
struct ResonanceReturnCoefficients {
    coupling: f32,
    shunt: f32,
}

impl ResonanceReturn {
    fn predict(
        self,
        output: f32,
        sample_rate: f32,
        profile: FilterProfile,
        coefficients: ResonanceReturnCoefficients,
    ) -> (f32, f32) {
        let (coupling_lowpass, coupling_lowpass_slope) =
            self.output_coupling.predict(output, coefficients.coupling);
        let buffer_drive = (output - coupling_lowpass) * output_buffer_gain();
        let buffer_drive_slope = (1.0 - coupling_lowpass_slope) * output_buffer_gain();
        let (buffer_output, buffer_shape_slope) =
            self.output_buffer
                .predict(buffer_drive, sample_rate, profile);
        let buffer_output_slope = buffer_drive_slope * buffer_shape_slope;

        let (shunt_lowpass, shunt_lowpass_slope) =
            self.input_shunt.predict(buffer_output, coefficients.shunt);
        let dc_gain = resonance_input_dc_gain(profile);
        let high_frequency_gain = resonance_input_high_frequency_gain(profile);
        let pin_voltage =
            high_frequency_gain * buffer_output + (dc_gain - high_frequency_gain) * shunt_lowpass;
        let pin_slope = (high_frequency_gain
            + (dc_gain - high_frequency_gain) * shunt_lowpass_slope)
            * buffer_output_slope;
        (pin_voltage, pin_slope)
    }

    fn next(
        &mut self,
        output: f32,
        sample_rate: f32,
        profile: FilterProfile,
        coefficients: ResonanceReturnCoefficients,
    ) -> (f32, f32) {
        let coupling_lowpass = self.output_coupling.next(output, coefficients.coupling);
        let buffer_drive = (output - coupling_lowpass) * output_buffer_gain();
        let buffer_output = self.output_buffer.next(buffer_drive, sample_rate, profile);

        let shunt_lowpass = self.input_shunt.next(buffer_output, coefficients.shunt);
        let dc_gain = resonance_input_dc_gain(profile);
        let high_frequency_gain = resonance_input_high_frequency_gain(profile);
        let pin_voltage =
            high_frequency_gain * buffer_output + (dc_gain - high_frequency_gain) * shunt_lowpass;
        (buffer_output, pin_voltage)
    }
}

#[derive(Clone, Copy, Debug)]
struct FilterCoefficientCache {
    cutoff_input_log2_hz: f32,
    sample_rate: f32,
    character: f32,
    warmup_position: f32,
    profile_index: usize,
    stage_coefficient: f32,
    resonance: f32,
    resonance_drive: f32,
    resonance_drive_profile_index: usize,
    resonance_sample_rate: f32,
    resonance_profile_index: usize,
    coupling_coefficient: f32,
    shunt_coefficient: f32,
    service_profile_index: usize,
    service_low_calibration_hz: f32,
    service_exponent: f32,
}

impl Default for FilterCoefficientCache {
    fn default() -> Self {
        Self {
            cutoff_input_log2_hz: 0.0,
            sample_rate: 0.0,
            character: 0.0,
            warmup_position: 0.0,
            profile_index: usize::MAX,
            stage_coefficient: 0.0,
            resonance: 0.0,
            resonance_drive: 0.0,
            resonance_drive_profile_index: usize::MAX,
            resonance_sample_rate: 0.0,
            resonance_profile_index: usize::MAX,
            coupling_coefficient: 0.0,
            shunt_coefficient: 0.0,
            service_profile_index: usize::MAX,
            service_low_calibration_hz: 0.0,
            service_exponent: 0.0,
        }
    }
}

impl FilterCoefficientCache {
    fn stage_coefficient(
        &mut self,
        cutoff_input_log2_hz: f32,
        sample_rate: f32,
        character: f32,
        warmup_position: f32,
        profile_index: usize,
        profile: FilterProfile,
    ) -> f32 {
        if self.cutoff_input_log2_hz.to_bits() != cutoff_input_log2_hz.to_bits()
            || self.sample_rate.to_bits() != sample_rate.to_bits()
            || self.character.to_bits() != character.to_bits()
            || self.warmup_position.to_bits() != warmup_position.to_bits()
            || self.profile_index != profile_index
        {
            let warmup_limit = TYPICAL_FILTER_WARMUP_DRIFT_RATIO
                + character.clamp(0.0, 1.0)
                    * (MAXIMUM_FILTER_WARMUP_DRIFT_RATIO - TYPICAL_FILTER_WARMUP_DRIFT_RATIO);
            let warmup_ratio = 1.0 + warmup_position * warmup_limit;
            let cutoff_hz =
                (self.service_trimmed_cutoff_hz(cutoff_input_log2_hz, profile_index, profile)
                    * warmup_ratio)
                    .clamp(1.0, sample_rate * MAXIMUM_NORMALIZED_CUTOFF);
            #[cfg(feature = "fast-math")]
            {
                self.stage_coefficient =
                    crate::realtime_math::tpt_coefficient(cutoff_hz / sample_rate);
            }
            #[cfg(not(feature = "fast-math"))]
            {
                let g = libm::tanf(core::f32::consts::PI * cutoff_hz / sample_rate);
                self.stage_coefficient = g / (1.0 + g);
            }
            self.cutoff_input_log2_hz = cutoff_input_log2_hz;
            self.sample_rate = sample_rate;
            self.character = character;
            self.warmup_position = warmup_position;
            self.profile_index = profile_index;
        }
        self.stage_coefficient
    }

    fn service_trimmed_cutoff_hz(
        &mut self,
        cutoff_log2_hz: f32,
        profile_index: usize,
        profile: FilterProfile,
    ) -> f32 {
        if self.service_profile_index != profile_index {
            let (low_calibration_hz, calibrated_exponent) = service_cutoff_calibration(profile);
            self.service_low_calibration_hz = low_calibration_hz;
            self.service_exponent = calibrated_exponent;
            self.service_profile_index = profile_index;
        }
        let exponent =
            (cutoff_log2_hz.max(0.0) - SERVICE_FILTER_REFERENCE_LOG2_HZ) * self.service_exponent;
        #[cfg(feature = "fast-math")]
        {
            self.service_low_calibration_hz * crate::realtime_math::exp2(exponent)
        }
        #[cfg(not(feature = "fast-math"))]
        {
            self.service_low_calibration_hz * libm::exp2f(exponent)
        }
    }

    fn resonance_drive(
        &mut self,
        resonance: f32,
        profile_index: usize,
        profile: FilterProfile,
    ) -> f32 {
        if self.resonance.to_bits() != resonance.to_bits()
            || self.resonance_drive_profile_index != profile_index
        {
            self.resonance_drive = resonance_drive_gain(resonance, profile);
            self.resonance = resonance;
            self.resonance_drive_profile_index = profile_index;
        }
        self.resonance_drive
    }

    fn resonance_return(
        &mut self,
        sample_rate: f32,
        profile_index: usize,
        profile: FilterProfile,
    ) -> ResonanceReturnCoefficients {
        if self.resonance_sample_rate.to_bits() != sample_rate.to_bits()
            || self.resonance_profile_index != profile_index
        {
            self.coupling_coefficient =
                one_pole_coefficient(output_coupling_corner_hz(), sample_rate);
            self.shunt_coefficient =
                one_pole_coefficient(resonance_input_pole_hz(profile), sample_rate);
            self.resonance_sample_rate = sample_rate;
            self.resonance_profile_index = profile_index;
        }
        ResonanceReturnCoefficients {
            coupling: self.coupling_coefficient,
            shunt: self.shunt_coefficient,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Cem3320Filter {
    stages: [TptStage; STAGE_COUNT],
    resonance_return: ResonanceReturn,
    noise_state: u32,
    profile_index: usize,
    operating_points: [CellOperatingPoint; STAGE_COUNT],
    warmup_position: f32,
    warmup_sample_phase: f64,
    last_output: f32,
    coefficient_cache: FilterCoefficientCache,
}

impl Default for Cem3320Filter {
    fn default() -> Self {
        Self {
            stages: [TptStage::default(); STAGE_COUNT],
            resonance_return: ResonanceReturn::default(),
            noise_state: 0x51f1_5e5d,
            profile_index: 2,
            operating_points: cell_operating_points(FILTER_PROFILES[2]),
            warmup_position: 0.0,
            warmup_sample_phase: 0.0,
            last_output: 0.0,
            coefficient_cache: FilterCoefficientCache::default(),
        }
    }
}

impl Cem3320Filter {
    pub fn with_profile(profile_index: usize) -> Self {
        Self {
            profile_index: profile_index % FILTER_PROFILES.len(),
            operating_points: cell_operating_points(
                FILTER_PROFILES[profile_index % FILTER_PROFILES.len()],
            ),
            noise_state: 0x51f1_5e5d ^ (profile_index as u32).wrapping_mul(0x9e37_79b9),
            ..Self::default()
        }
    }

    /// Return the four cells and the resonance return to rest while keeping
    /// the device profile, warm-up position and noise sequence. Used when a
    /// dormant card resumes: its oscillators kept running but its filter was
    /// not advanced, so the held state no longer matches their phase.
    pub fn clear_signal_state(&mut self) {
        self.stages = [TptStage::default(); STAGE_COUNT];
        self.resonance_return = ResonanceReturn::default();
        self.last_output = 0.0;
    }

    pub fn next(&mut self, input: f32, cutoff_hz: f32, resonance: f32, sample_rate: f32) -> f32 {
        self.next_with_character(input, cutoff_hz, resonance, sample_rate, 0.0)
    }

    pub fn next_with_character(
        &mut self,
        input: f32,
        cutoff_hz: f32,
        resonance: f32,
        sample_rate: f32,
        character: f32,
    ) -> f32 {
        self.next_with_character_log2(
            input,
            libm::log2f(cutoff_hz.max(1.0)),
            resonance,
            sample_rate,
            character,
        )
    }

    /// Process one sample when the cutoff is already expressed as log2(Hz).
    ///
    /// The panel, keyboard and modulation sources are octave-domain control
    /// voltages. Keeping that representation through the service-scale trim
    /// avoids an exp2/log2 round trip in the audio thread.
    pub fn next_with_character_log2(
        &mut self,
        input: f32,
        cutoff_log2_hz: f32,
        resonance: f32,
        sample_rate: f32,
        character: f32,
    ) -> f32 {
        let sample_rate = sample_rate.max(1.0);
        let profile = FILTER_PROFILES[self.profile_index];
        self.advance_warmup(sample_rate);
        let coefficient = self.coefficient_cache.stage_coefficient(
            cutoff_log2_hz,
            sample_rate,
            character,
            self.warmup_position,
            self.profile_index,
            profile,
        );
        let resonance_drive =
            self.coefficient_cache
                .resonance_drive(resonance, self.profile_index, profile);
        let resonance_coefficients =
            self.coefficient_cache
                .resonance_return(sample_rate, self.profile_index, profile);
        let thermal_noise = self.next_thermal_noise();
        let open_input = input + thermal_noise;
        let mut signal = if resonance_drive > 0.0 {
            #[cfg(feature = "delayed-low-resonance")]
            if resonance_drive < resonance_drive_gain(0.16, profile) {
                // In the contractive low-Q region, the physical return path's
                // capacitor memories already provide a one-sample prediction.
                // Reusing that state avoids a redundant four-cell Newton
                // probe; stronger resonance retains the instantaneous solver.
                let (resonance_voltage, _) = self.resonance_return.predict(
                    self.last_output,
                    sample_rate,
                    profile,
                    resonance_coefficients,
                );
                open_input - resonance_voltage * resonance_drive
            } else {
                let feedback_output =
                    if coefficient < 0.35 && cfg!(feature = "delayed-low-resonance") {
                        self.solve_feedback_iterations(
                            open_input,
                            coefficient,
                            resonance_drive,
                            sample_rate,
                            profile,
                            resonance_coefficients,
                            1,
                        )
                        .0
                    } else {
                        self.solve_feedback(
                            open_input,
                            coefficient,
                            resonance_drive,
                            sample_rate,
                            profile,
                            resonance_coefficients,
                        )
                    };
                let (resonance_voltage, _) = self.resonance_return.predict(
                    feedback_output,
                    sample_rate,
                    profile,
                    resonance_coefficients,
                );
                open_input - resonance_voltage * resonance_drive
            }
            #[cfg(not(feature = "delayed-low-resonance"))]
            {
                let feedback_output = self.solve_feedback(
                    open_input,
                    coefficient,
                    resonance_drive,
                    sample_rate,
                    profile,
                    resonance_coefficients,
                );
                let (resonance_voltage, _) = self.resonance_return.predict(
                    feedback_output,
                    sample_rate,
                    profile,
                    resonance_coefficients,
                );
                open_input - resonance_voltage * resonance_drive
            }
        } else {
            open_input
        };
        for (index, stage) in self.stages.iter_mut().enumerate() {
            if index > 0 {
                signal *= interstage_passband_gain();
            }
            signal = stage.next(signal, coefficient, profile, self.operating_points[index]);
        }
        if signal.is_finite() {
            let (buffered_output, _) =
                self.resonance_return
                    .next(signal, sample_rate, profile, resonance_coefficients);
            self.last_output = signal;
            buffered_output
        } else {
            self.stages = [TptStage::default(); STAGE_COUNT];
            self.resonance_return = ResonanceReturn::default();
            self.last_output = 0.0;
            0.0
        }
    }

    fn solve_feedback(
        &self,
        input: f32,
        coefficient: f32,
        resonance_drive: f32,
        sample_rate: f32,
        profile: FilterProfile,
        resonance_coefficients: ResonanceReturnCoefficients,
    ) -> f32 {
        if resonance_drive <= 0.0 {
            return self.predict_path(input, coefficient, profile).0;
        }
        // Below the service-manual self-oscillation window the loop is
        // contractive enough for one Newton correction. Preserve all three
        // iterations where resonance can sustain or clip.
        let iterations =
            if resonance_drive < resonance_drive_gain(0.65, profile) && coefficient < 0.35 {
                1
            } else {
                FEEDBACK_SOLVER_ITERATIONS
            };
        let (estimate, residual) = self.solve_feedback_iterations(
            input,
            coefficient,
            resonance_drive,
            sample_rate,
            profile,
            resonance_coefficients,
            iterations,
        );
        // The single-iteration path is a deliberate approximation -- one
        // Newton step from the previous output, not a solve -- so it is
        // left exactly as it is. Only the full solve, which claims to close
        // the loop, is held to closing it.
        if iterations == 1 || residual.abs() <= UNCLOSED_LOOP_VOLTS {
            return estimate;
        }
        self.solve_feedback_bracketed(
            input,
            coefficient,
            resonance_drive,
            sample_rate,
            profile,
            resonance_coefficients,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn solve_feedback_iterations(
        &self,
        input: f32,
        coefficient: f32,
        resonance_drive: f32,
        sample_rate: f32,
        profile: FilterProfile,
        resonance_coefficients: ResonanceReturnCoefficients,
        iterations: usize,
    ) -> (f32, f32) {
        let (floor, ceiling) = self.last_cell_output_range(profile);
        let mut estimate = self.last_output.clamp(floor, ceiling);
        let mut last_residual = 0.0_f32;
        for _ in 0..iterations {
            let (resonance_voltage, resonance_slope) = self.resonance_return.predict(
                estimate,
                sample_rate,
                profile,
                resonance_coefficients,
            );
            let (predicted, path_slope) = self.predict_path(
                input - resonance_voltage * resonance_drive,
                coefficient,
                profile,
            );
            let residual = estimate - predicted;
            last_residual = residual;
            let derivative = 1.0 + resonance_drive * resonance_slope.max(0.0) * path_slope.max(0.0);
            let correction = residual / derivative.max(1.0);
            let next = (estimate - correction).clamp(floor, ceiling);
            // Each iteration is a pure function of the estimate: the filter's
            // state is read, never written, until the solve is over. So once
            // an iteration hands back the very bits it was given, every
            // iteration after it would hand back the same bits, and there
            // is nothing left to compute. At the strongest resonance, where
            // three iterations are asked for, the estimate has settled after
            // one on four samples in ten and after two on three more.
            if next.to_bits() == estimate.to_bits() {
                break;
            }
            estimate = next;
        }
        (estimate, last_residual)
    }

    /// The solve for the samples Newton will not close.
    ///
    /// Newton is a local method and the loop it is pointed at is not
    /// locally well behaved once the cutoff clamp opens the filter and the
    /// resonance approaches self-oscillation. A first step from a saturated
    /// cell arrives with a path slope of 1e-13, so the derivative is 1, so
    /// the step is the whole residual, and the estimate lands on the far
    /// side of the root. Sometimes the following steps shrink and it
    /// converges after four or five; for about a quarter of the samples in
    /// that region they do not shrink, and the estimate settles into a
    /// cycle no number of iterations escapes -- sixty-four leave the
    /// residual three did.
    ///
    /// What is true in that region, at every sample of it, is that the
    /// cells clamp to the rails and the loop is continuous between them, so
    /// the root is bracketed by the rails themselves. That is the property
    /// this uses. Newton's step is kept where it lands inside the bracket
    /// and falls back to a bisection where it does not, which is the
    /// standard safeguard: Newton's speed where Newton is right, and the
    /// bracket's guarantee everywhere else.
    ///
    /// It runs only after the plain solve has failed to close, so the
    /// samples Newton already solves reach this not at all and keep their
    /// bits exactly.
    #[allow(clippy::too_many_arguments)]
    fn solve_feedback_bracketed(
        &self,
        input: f32,
        coefficient: f32,
        resonance_drive: f32,
        sample_rate: f32,
        profile: FilterProfile,
        resonance_coefficients: ResonanceReturnCoefficients,
    ) -> f32 {
        let (floor, ceiling) = self.last_cell_output_range(profile);
        // `g(x) = x - path(input - return(x) * drive)`, whose root is the
        // output the loop settles at, together with the slope Newton wants.
        let loop_error = |estimate: f32| -> (f32, f32) {
            let (resonance_voltage, resonance_slope) = self.resonance_return.predict(
                estimate,
                sample_rate,
                profile,
                resonance_coefficients,
            );
            let (predicted, path_slope) = self.predict_path(
                input - resonance_voltage * resonance_drive,
                coefficient,
                profile,
            );
            // At least one by construction, both slopes being clamped
            // at zero, so dividing by it never needs a guard.
            (
                estimate - predicted,
                1.0 + resonance_drive * resonance_slope.max(0.0) * path_slope.max(0.0),
            )
        };

        // Orient the bracket so `low` is the end whose error is negative.
        let low_error = loop_error(floor).0;
        let high_error = loop_error(ceiling).0;
        if low_error == 0.0 {
            return floor;
        }
        if high_error == 0.0 {
            return ceiling;
        }
        if low_error.is_sign_negative() == high_error.is_sign_negative() {
            // No sign change between the rails, so there is nothing to
            // bracket. Nothing observed reaches this; the rail closer to
            // closing the loop is the honest answer if anything does.
            return if low_error.abs() <= high_error.abs() {
                floor
            } else {
                ceiling
            };
        }
        let (mut low, mut high) = if low_error.is_sign_negative() {
            (floor, ceiling)
        } else {
            (ceiling, floor)
        };

        // Newton where it behaves, a bisection where it does not, and the
        // step required to at least halve or the bisection takes over. That
        // last clause is what makes this terminate: without it Newton keeps
        // landing inside the bracket while barely moving either end, which
        // is exactly the cycle it falls into here.
        let mut estimate = 0.0;
        let mut span = (high - low).abs();
        let mut previous_span = span;
        let (mut error, mut derivative) = loop_error(estimate);
        for _ in 0..BRACKETED_SOLVER_ITERATIONS {
            let newton_leaves_bracket = ((estimate - high) * derivative - error)
                * ((estimate - low) * derivative - error)
                > 0.0;
            let newton_is_too_slow = (2.0 * error).abs() > (previous_span * derivative).abs();
            previous_span = span;
            if newton_leaves_bracket || newton_is_too_slow {
                span = 0.5 * (high - low);
                estimate = low + span;
            } else {
                span = error / derivative;
                estimate -= span;
            }
            // The bracket is down to the last f32 steps, so nothing further
            // can move the answer.
            if span.abs() <= (ceiling - floor) * 0.5 * f32::EPSILON {
                break;
            }
            let next = loop_error(estimate);
            error = next.0;
            derivative = next.1;
            if error.is_sign_negative() {
                low = estimate;
            } else {
                high = estimate;
            }
        }
        estimate
    }

    /// Output rails of the fourth cell about its own rest point.
    fn last_cell_output_range(&self, profile: FilterProfile) -> (f32, f32) {
        let ceiling = output_ceiling(profile);
        let rest = self.operating_points[STAGE_COUNT - 1].rest_output_volts;
        (-ceiling - rest, ceiling - rest)
    }

    fn predict_path(&self, input: f32, coefficient: f32, profile: FilterProfile) -> (f32, f32) {
        let mut signal = input;
        let mut slope = 1.0;
        for (index, stage) in self.stages.into_iter().enumerate() {
            if index > 0 {
                signal *= interstage_passband_gain();
                slope *= interstage_passband_gain();
            }
            let (output, stage_slope) =
                stage.predict(signal, coefficient, profile, self.operating_points[index]);
            signal = output;
            slope *= stage_slope;
        }
        (signal, slope)
    }

    fn advance_warmup(&mut self, sample_rate: f32) {
        self.warmup_sample_phase += f64::from(FILTER_WARMUP_UPDATE_RATE_HZ);
        while self.warmup_sample_phase >= f64::from(sample_rate) {
            self.warmup_sample_phase -= f64::from(sample_rate);
            self.step_warmup();
        }
    }

    fn step_warmup(&mut self) {
        let time_constant = FILTER_WARMUP_TIME_CONSTANT_SECONDS[self.profile_index];
        let alpha = 1.0 - libm::expf(-1.0 / (FILTER_WARMUP_UPDATE_RATE_HZ * time_constant));
        self.warmup_position +=
            (FILTER_WARMUP_TARGETS[self.profile_index] - self.warmup_position) * alpha;
        self.warmup_position = self.warmup_position.clamp(-1.0, 1.0);
    }

    #[cfg(test)]
    fn warmup_frequency_ratio(&self, character: f32) -> f32 {
        let limit = TYPICAL_FILTER_WARMUP_DRIFT_RATIO
            + character.clamp(0.0, 1.0)
                * (MAXIMUM_FILTER_WARMUP_DRIFT_RATIO - TYPICAL_FILTER_WARMUP_DRIFT_RATIO);
        1.0 + self.warmup_position * limit
    }

    fn next_thermal_noise(&mut self) -> f32 {
        let mut state = self.noise_state;
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        self.noise_state = state;
        let normalized = state as f32 / u32::MAX as f32;
        (normalized * 2.0 - 1.0) * THERMAL_NOISE_LEVEL_VOLTS
    }

    #[cfg(test)]
    fn energy(self) -> f32 {
        self.stages.iter().map(|stage| stage.state.abs()).sum()
    }
}

fn resonance_drive_gain(value: f32, profile: FilterProfile) -> f32 {
    resonance_gm(value, profile) * equivalent_feedback_ohms()
}

fn resonance_gm(value: f32, profile: FilterProfile) -> f32 {
    nominal_resonance_gm(value) * profile.resonance_gm_ratio
}

fn nominal_resonance_gm(value: f32) -> f32 {
    resonance_gm_from_current(resonance_control_current_amps(value))
}

fn resonance_gm_from_current(current: f32) -> f32 {
    let current = current.max(0.0);
    RESONANCE_GM_LIMIT_MHOS * current / (current + RESONANCE_GM_HALF_SATURATION_AMPS)
}

fn resonance_control_current_amps(value: f32) -> f32 {
    // 1/12 V per stored code: 10.000 V at the panel's code-120 ceiling.
    rf_5_contract::hardware::normalized_control_volts(value) / RESONANCE_CONTROL_RESISTOR_OHMS
}

fn one_pole_coefficient(frequency_hz: f32, sample_rate: f32) -> f32 {
    let g = libm::tanf(core::f32::consts::PI * frequency_hz / sample_rate.max(1.0));
    g / (1.0 + g)
}

fn output_coupling_corner_hz() -> f32 {
    1.0 / (2.0
        * core::f32::consts::PI
        * OUTPUT_COUPLING_LOAD_OHMS
        * OUTPUT_COUPLING_CAPACITANCE_FARADS)
}

fn output_buffer_gain() -> f32 {
    1.0 + OUTPUT_BUFFER_FEEDBACK_OHMS / OUTPUT_BUFFER_GROUND_OHMS
}

#[cfg(test)]
fn output_buffer(value: f32, profile: FilterProfile) -> f32 {
    output_buffer_target(value, profile)
}

#[inline(always)]
fn output_buffer_target(value: f32, profile: FilterProfile) -> f32 {
    let ceiling = profile.output_buffer_swing_volts;
    let normalized = (value / ceiling).clamp(-64.0, 64.0);
    #[cfg(feature = "fast-math")]
    let curved_normalized = soft_knee_thirty_second_value(normalized);
    #[cfg(not(feature = "fast-math"))]
    let curved_normalized = {
        let squared = normalized * normalized;
        let fourth = squared * squared;
        let eighth = fourth * fourth;
        let sixteenth = eighth * eighth;
        let thirty_second = sixteenth * sixteenth;
        normalized
            * reciprocal_power_of_two_root(
                1.0 + thirty_second,
                OUTPUT_BUFFER_SOFT_KNEE_ORDER.ilog2() as usize,
            )
    };
    (ceiling * curved_normalized).clamp(-ceiling, ceiling)
}

fn output_buffer_with_slope(value: f32, profile: FilterProfile) -> (f32, f32) {
    let ceiling = profile.output_buffer_swing_volts;
    let unclamped = value / ceiling;
    let normalized = unclamped.clamp(-64.0, 64.0);
    #[cfg(feature = "fast-math")]
    let (curved_normalized, knee_slope) = soft_knee_thirty_second(normalized);
    #[cfg(not(feature = "fast-math"))]
    let (curved_normalized, knee_slope) = {
        let squared = normalized * normalized;
        let fourth = squared * squared;
        let eighth = fourth * fourth;
        let sixteenth = eighth * eighth;
        let thirty_second = sixteenth * sixteenth;
        let soft_base = 1.0 + thirty_second;
        let reciprocal_root =
            reciprocal_power_of_two_root(soft_base, OUTPUT_BUFFER_SOFT_KNEE_ORDER.ilog2() as usize);
        (normalized * reciprocal_root, reciprocal_root / soft_base)
    };
    let curved = ceiling * curved_normalized;
    let output = curved.clamp(-ceiling, ceiling);
    let slope = if unclamped == normalized && output == curved {
        knee_slope
    } else {
        0.0
    };
    (output, slope)
}

fn parallel_ohms(left: f32, right: f32) -> f32 {
    left * right / (left + right)
}

#[cfg(test)]
fn output_buffer_audio_load_ohms(profile: FilterProfile) -> f32 {
    let resonance_load =
        RESONANCE_RETURN_OHMS + parallel_ohms(profile.resonance_input_ohms, RESONANCE_SHUNT_OHMS);
    let feedback_load = OUTPUT_BUFFER_FEEDBACK_OHMS + OUTPUT_BUFFER_GROUND_OHMS;
    parallel_ohms(
        parallel_ohms(FINAL_VCA_INPUT_OHMS, resonance_load),
        feedback_load,
    )
}

fn resonance_input_dc_gain(profile: FilterProfile) -> f32 {
    profile.resonance_input_ohms / (RESONANCE_RETURN_OHMS + profile.resonance_input_ohms)
}

fn resonance_input_high_frequency_gain(profile: FilterProfile) -> f32 {
    let load = parallel_ohms(profile.resonance_input_ohms, RESONANCE_SHUNT_OHMS);
    load / (RESONANCE_RETURN_OHMS + load)
}

fn resonance_input_pole_hz(profile: FilterProfile) -> f32 {
    let conductance_sum = 1.0 / RESONANCE_RETURN_OHMS
        + 1.0 / profile.resonance_input_ohms
        + 1.0 / RESONANCE_SHUNT_OHMS;
    let shunt_state_share = (1.0 / RESONANCE_SHUNT_OHMS) / conductance_sum;
    (1.0 - shunt_state_share)
        / (2.0 * core::f32::consts::PI * RESONANCE_SHUNT_OHMS * RESONANCE_SHUNT_CAPACITANCE_FARADS)
}

#[cfg(test)]
fn resonance_audio_band_feedback(value: f32, profile: FilterProfile) -> f32 {
    resonance_drive_gain(value, profile)
        * output_buffer_gain()
        * resonance_input_high_frequency_gain(profile)
}

fn equivalent_feedback_ohms() -> f32 {
    CELL_FEEDBACK_OHMS * BUFFER_OUTPUT_IMPEDANCE_OHMS
        / (CELL_FEEDBACK_OHMS + BUFFER_OUTPUT_IMPEDANCE_OHMS)
}

fn interstage_passband_gain() -> f32 {
    equivalent_feedback_ohms() / INTERSTAGE_COUPLING_OHMS
}

#[cfg(test)]
fn service_trimmed_cutoff_hz(cutoff_hz: f32, profile: FilterProfile) -> f32 {
    let (low_calibration_hz, calibrated_exponent) = service_cutoff_calibration(profile);
    let cutoff_ratio = cutoff_hz.max(1.0) / SERVICE_FILTER_REFERENCE_HZ;
    low_calibration_hz * libm::exp2f(libm::log2f(cutoff_ratio) * calibrated_exponent)
}

fn service_cutoff_calibration(profile: FilterProfile) -> (f32, f32) {
    let low_calibration_hz = resonance_calibrated_pole_hz(SERVICE_FILTER_REFERENCE_HZ, profile);
    let high_calibration_hz =
        resonance_calibrated_pole_hz(SERVICE_FILTER_REFERENCE_HZ * 2.0, profile);
    let calibrated_exponent =
        libm::logf(high_calibration_hz / low_calibration_hz) / core::f32::consts::LN_2;
    let untrimmed_exponent =
        NOMINAL_POLE_SENSITIVITY_MV_PER_DECADE / profile.pole_sensitivity_mv_per_decade;
    let populated_scale_trim = calibrated_exponent / untrimmed_exponent;
    (
        low_calibration_hz,
        untrimmed_exponent * populated_scale_trim,
    )
}

fn resonance_calibrated_pole_hz(target_hz: f32, profile: FilterProfile) -> f32 {
    let coupling_phase = libm::atanf(output_coupling_corner_hz() / target_hz);
    let normalized_frequency = target_hz / resonance_input_pole_hz(profile);
    let transition =
        resonance_input_dc_gain(profile) - resonance_input_high_frequency_gain(profile);
    let denominator = 1.0 + normalized_frequency * normalized_frequency;
    let input_real = resonance_input_high_frequency_gain(profile) + transition / denominator;
    let input_imaginary = -transition * normalized_frequency / denominator;
    let input_phase = libm::atan2f(input_imaginary, input_real);
    let required_cell_phase =
        (core::f32::consts::PI + coupling_phase + input_phase) / STAGE_COUNT as f32;
    target_hz / libm::tanf(required_cell_phase)
}

fn cell_output(value: f32, profile: FilterProfile) -> f32 {
    let ceiling = output_ceiling(profile);
    let normalized = (value / ceiling).clamp(-64.0, 64.0);
    #[cfg(feature = "fast-math")]
    let symmetric_normalized = soft_knee_sixteenth_value(normalized);
    #[cfg(not(feature = "fast-math"))]
    let symmetric_normalized = {
        let squared = normalized * normalized;
        let fourth = squared * squared;
        let eighth = fourth * fourth;
        let sixteenth = eighth * eighth;
        normalized * reciprocal_power_of_two_root(1.0 + sixteenth, 4)
    };
    let symmetric = ceiling * symmetric_normalized;
    let reference_amplitude = ceiling * SPECIFIED_SIGNAL_FRACTION_OF_CLIP;
    let even_coefficient =
        2.0 * profile.passband_second_harmonic * CELL_SECOND_HARMONIC_SHARE / reference_amplitude;
    let curved = symmetric + even_coefficient * symmetric * symmetric;
    curved.clamp(-ceiling, ceiling)
}

/// Cell output about its rest point, `g(offset + x) - g(offset)`.
///
/// Inside the knee's linear half the difference is formed analytically:
/// signals far below one f32 step of the rest voltage (thermal noise seeding
/// self-oscillation at high rates) would otherwise vanish in the subtraction.
/// Where the knee bends the signal is volts and the direct form is exact.
fn cell_output_at(value: f32, profile: FilterProfile, point: CellOperatingPoint) -> f32 {
    let ceiling = output_ceiling(profile);
    let offset = point.offset_volts;
    let driven = value + offset;
    let normalized = driven / ceiling;
    if !point.linear_offset || normalized.abs() >= 0.5 {
        return cell_output(driven, profile) - point.rest_output_volts;
    }
    let knee_driven = sixteenth_power(normalized);
    let driven_root = sixteenth_knee_root(knee_driven);
    // s(v) = v r(v) with r = (1 + u)^(-1/16); r1 - r2 = -(u1 - u2) / 16 to
    // far below f32 resolution while u stays under 2^-16.
    let symmetric_difference =
        value * driven_root - offset * (knee_driven - point.knee_offset) * (1.0 / 16.0);
    symmetric_difference
        * (1.0 + point.even_rest_term + cell_even_coefficient(profile) * symmetric_difference)
}

fn sixteenth_power(normalized: f32) -> f32 {
    let squared = normalized * normalized;
    let fourth = squared * squared;
    let eighth = fourth * fourth;
    eighth * eighth
}

fn sixteenth_knee_root(excess: f32) -> f32 {
    #[cfg(feature = "fast-math")]
    {
        crate::realtime_math::inverse_sixteenth_root_one_plus(excess)
    }
    #[cfg(not(feature = "fast-math"))]
    {
        reciprocal_power_of_two_root(1.0 + excess, 4)
    }
}

fn cell_even_coefficient(profile: FilterProfile) -> f32 {
    let reference_amplitude = output_ceiling(profile) * SPECIFIED_SIGNAL_FRACTION_OF_CLIP;
    2.0 * profile.passband_second_harmonic * CELL_SECOND_HARMONIC_SHARE / reference_amplitude
}

fn output_ceiling(profile: FilterProfile) -> f32 {
    profile.output_clip_vpp * 0.5
}

fn cell_output_with_slope(value: f32, profile: FilterProfile) -> (f32, f32) {
    let ceiling = output_ceiling(profile);
    let unclamped = value / ceiling;
    let normalized = (value / ceiling).clamp(-64.0, 64.0);
    // A sixteenth-order soft knee remains nearly linear at the data sheet's
    // distortion test level, then approaches the published clipping swing.
    // Unlike tanh, it does not inject a large third harmonic before clipping.
    #[cfg(feature = "fast-math")]
    let (symmetric_normalized, knee_slope) = soft_knee_sixteenth(normalized);
    #[cfg(not(feature = "fast-math"))]
    let (symmetric_normalized, knee_slope) = {
        let squared = normalized * normalized;
        let fourth = squared * squared;
        let eighth = fourth * fourth;
        let sixteenth = eighth * eighth;
        let soft_base = 1.0 + sixteenth;
        let reciprocal_root = reciprocal_power_of_two_root(soft_base, 4);
        (normalized * reciprocal_root, reciprocal_root / soft_base)
    };
    let symmetric = ceiling * symmetric_normalized;
    let symmetric_slope = if unclamped == normalized {
        knee_slope
    } else {
        0.0
    };
    // y = x + k*x^2 has H2/fundamental ~= k*A/2. Calibrate k at the specified
    // signal amplitude (3 dB below clipping), so each profile's value maps to
    // the stated 0.1-0.3% passband measurement rather than to an arbitrary
    // normalized amplitude. The tiny DC term reflects operating-point shift.
    let reference_amplitude = ceiling * SPECIFIED_SIGNAL_FRACTION_OF_CLIP;
    let even_coefficient =
        2.0 * profile.passband_second_harmonic * CELL_SECOND_HARMONIC_SHARE / reference_amplitude;
    let even_harmonic = even_coefficient * symmetric * symmetric;
    let curved = symmetric + even_harmonic;
    let output = curved.clamp(-ceiling, ceiling);
    let slope = if output == curved {
        symmetric_slope * (1.0 + 2.0 * even_coefficient * symmetric)
    } else {
        0.0
    };
    (output, slope.max(0.0))
}

#[cfg(feature = "fast-math")]
#[inline(always)]
fn soft_knee_sixteenth(normalized: f32) -> (f32, f32) {
    let magnitude = normalized.abs();
    if magnitude <= 1.0 {
        let squared = magnitude * magnitude;
        let fourth = squared * squared;
        let eighth = fourth * fourth;
        let excess = eighth * eighth;
        let root = crate::realtime_math::inverse_sixteenth_root_one_plus(excess);
        (normalized * root, root / (1.0 + excess))
    } else {
        let inverse = 1.0 / magnitude;
        let squared = inverse * inverse;
        let fourth = squared * squared;
        let eighth = fourth * fourth;
        let excess = eighth * eighth;
        let root = crate::realtime_math::inverse_sixteenth_root_one_plus(excess);
        let inverse_sixteenth = excess;
        (
            normalized.signum() * root,
            inverse * inverse_sixteenth * root / (1.0 + excess),
        )
    }
}

#[cfg(feature = "fast-math")]
#[inline(always)]
fn soft_knee_sixteenth_value(normalized: f32) -> f32 {
    let magnitude = normalized.abs();
    if magnitude <= 1.0 {
        let squared = magnitude * magnitude;
        let fourth = squared * squared;
        let eighth = fourth * fourth;
        let excess = eighth * eighth;
        normalized * crate::realtime_math::inverse_sixteenth_root_one_plus(excess)
    } else {
        let inverse = 1.0 / magnitude;
        let squared = inverse * inverse;
        let fourth = squared * squared;
        let eighth = fourth * fourth;
        let excess = eighth * eighth;
        normalized.signum() * crate::realtime_math::inverse_sixteenth_root_one_plus(excess)
    }
}

#[cfg(feature = "fast-math")]
#[inline(always)]
fn soft_knee_thirty_second(normalized: f32) -> (f32, f32) {
    let magnitude = normalized.abs();
    if magnitude <= 1.0 {
        let squared = magnitude * magnitude;
        let fourth = squared * squared;
        let eighth = fourth * fourth;
        let sixteenth = eighth * eighth;
        let excess = sixteenth * sixteenth;
        let root = crate::realtime_math::inverse_thirty_second_root_one_plus(excess);
        (normalized * root, root / (1.0 + excess))
    } else {
        let inverse = 1.0 / magnitude;
        let squared = inverse * inverse;
        let fourth = squared * squared;
        let eighth = fourth * fourth;
        let sixteenth = eighth * eighth;
        let excess = sixteenth * sixteenth;
        let root = crate::realtime_math::inverse_thirty_second_root_one_plus(excess);
        (
            normalized.signum() * root,
            inverse * excess * root / (1.0 + excess),
        )
    }
}

#[cfg(feature = "fast-math")]
#[inline(always)]
fn soft_knee_thirty_second_value(normalized: f32) -> f32 {
    let magnitude = normalized.abs();
    if magnitude <= 1.0 {
        let squared = magnitude * magnitude;
        let fourth = squared * squared;
        let eighth = fourth * fourth;
        let sixteenth = eighth * eighth;
        let excess = sixteenth * sixteenth;
        normalized * crate::realtime_math::inverse_thirty_second_root_one_plus(excess)
    } else {
        let inverse = 1.0 / magnitude;
        let squared = inverse * inverse;
        let fourth = squared * squared;
        let eighth = fourth * fourth;
        let sixteenth = eighth * eighth;
        let excess = sixteenth * sixteenth;
        normalized.signum() * crate::realtime_math::inverse_thirty_second_root_one_plus(excess)
    }
}

/// Evaluate the fixed 16th- and 32nd-order soft knees with square-root
/// operations. The generic `powf` route computes logarithms and exponentials,
/// even though these two roots are exact powers of two.
#[cfg(any(not(feature = "fast-math"), test))]
#[inline(always)]
fn reciprocal_power_of_two_root(value: f32, square_roots: usize) -> f32 {
    // In the passband, adding the high-order knee term commonly rounds to
    // exactly one in f32. Returning that exact result avoids four or five
    // square roots without changing a single output bit.
    if value == 1.0 {
        return 1.0;
    }
    let mut root = value;
    for _ in 0..square_roots {
        root = libm::sqrtf(root);
    }
    1.0 / root
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The solver may stop early only where continuing would change nothing.
    ///
    /// This runs the loop the long way, every iteration unconditionally, and
    /// compares bits with the shipped solver across a self-oscillating sweep
    /// of cutoffs, resonances and drive levels.
    #[test]
    fn stopping_at_a_settled_estimate_returns_the_full_solve_bit_for_bit() {
        let mut filter = Cem3320Filter::default();
        let sample_rate = 96_000.0;
        let profile = FILTER_PROFILES[filter.profile_index];
        let mut compared = 0_u64;
        for step in 0..20_000_u32 {
            let cutoff_log2_hz = 6.0 + (step % 997) as f32 / 997.0 * 8.0;
            let resonance = 0.7 + (step % 331) as f32 / 331.0 * 0.3;
            let input = libm::sinf(step as f32 * 0.0731) * (1.0 + (step % 17) as f32);
            let coefficient = filter.coefficient_cache.stage_coefficient(
                cutoff_log2_hz,
                sample_rate,
                0.5,
                filter.warmup_position,
                filter.profile_index,
                profile,
            );
            let resonance_drive =
                filter
                    .coefficient_cache
                    .resonance_drive(resonance, filter.profile_index, profile);
            let resonance_coefficients = filter.coefficient_cache.resonance_return(
                sample_rate,
                filter.profile_index,
                profile,
            );
            if resonance_drive > 0.0 {
                let ceiling = output_ceiling(profile);
                let mut reference = filter.last_output.clamp(-ceiling, ceiling);
                for _ in 0..FEEDBACK_SOLVER_ITERATIONS {
                    let (resonance_voltage, resonance_slope) = filter.resonance_return.predict(
                        reference,
                        sample_rate,
                        profile,
                        resonance_coefficients,
                    );
                    let (predicted, path_slope) = filter.predict_path(
                        input - resonance_voltage * resonance_drive,
                        coefficient,
                        profile,
                    );
                    let residual = reference - predicted;
                    let derivative =
                        1.0 + resonance_drive * resonance_slope.max(0.0) * path_slope.max(0.0);
                    let correction = residual / derivative.max(1.0);
                    reference = (reference - correction).clamp(-ceiling, ceiling);
                }
                let shipped = filter
                    .solve_feedback_iterations(
                        input,
                        coefficient,
                        resonance_drive,
                        sample_rate,
                        profile,
                        resonance_coefficients,
                        FEEDBACK_SOLVER_ITERATIONS,
                    )
                    .0;
                assert_eq!(shipped.to_bits(), reference.to_bits(), "paso {step}");
                compared += 1;
            }
            let _ =
                filter.next_with_character_log2(input, cutoff_log2_hz, resonance, sample_rate, 0.5);
        }
        assert!(
            compared > 10_000,
            "el barrido apenas ejercito el solver: {compared}"
        );
    }

    /// The reference root, over every value the knees can hand it.
    ///
    /// Seven scattered values used to stand for this. They are the wrong
    /// shape of evidence: the knee feeds `1 + x^16` for `|x|` up to the
    /// clamp of 64, a continuum spanning twenty-eight decades, and a
    /// function can be exact at seven points and wrong between them. This
    /// walks the argument the caller actually produces, in sixty-four
    /// thousand steps, and states one bound over the lot.
    #[test]
    fn power_of_two_roots_track_the_generic_reference() {
        let mut worst = 0.0_f32;
        for step in 0..=64_000_u32 {
            let normalized = step as f32 / 1_000.0;
            let value = 1.0 + libm::powf(normalized, 16.0);
            let specialized = reciprocal_power_of_two_root(value, 4);
            let reference = 1.0 / libm::powf(value, 1.0 / 16.0);
            worst = worst.max((specialized - reference).abs() / reference);
        }
        assert!(worst <= 3.0e-7, "orden 16: {worst}");

        // The thirty-second-order knee is only ever asked for arguments that
        // stay finite. Where that stops being true, and why it has never
        // mattered, is the next test.
        let mut worst = 0.0_f32;
        for step in 0..16_000_u32 {
            let normalized = step as f32 / 1_000.0;
            let value = 1.0 + libm::powf(normalized, 32.0);
            let specialized = reciprocal_power_of_two_root(value, 5);
            let reference = 1.0 / libm::powf(value, 1.0 / 32.0);
            worst = worst.max((specialized - reference).abs() / reference);
        }
        assert!(worst <= 3.0e-7, "orden 32: {worst}");
    }

    /// Where the reference knee stops being a curve, and how far that is
    /// from anywhere the instrument goes.
    ///
    /// `1 + x^32` leaves f32 at `x = 16`, and past there the reference
    /// branch returns zero where it should return the clipping swing. The
    /// cheap branch, which is what ships, does not: it evaluates the
    /// reciprocal on the far side and stays on the curve. So this is a
    /// latent fault in the PRECISE build -- the one
    /// `compare-portable-reference` treats as ground truth -- and the only
    /// reason it has never shown is the distance proved below.
    ///
    /// That distance is an argument, not a sweep. The fourth cell's output
    /// is clamped to the cell ceiling, and a one-pole lowpass of a signal
    /// bounded by C is itself bounded by C, so the buffer is driven by at
    /// most `2C * gain`. Every input is covered, not a sample of them.
    #[test]
    fn the_reference_knee_overflows_far_above_anything_the_filter_reaches() {
        assert!(!(1.0_f32 + libm::powf(16.0, 32.0)).is_finite());
        assert_eq!(reciprocal_power_of_two_root(f32::INFINITY, 5), 0.0);

        for profile in FILTER_PROFILES {
            let reachable = 2.0 * output_ceiling(profile) * output_buffer_gain()
                / profile.output_buffer_swing_volts;
            assert!(
                reachable < 8.0,
                "el buffer puede llegar a {reachable}, y la referencia degenera en 16"
            );
        }
    }

    /// The cheap knee and the reference knee are the same curve.
    ///
    /// Nothing tested this, in either direction. The two are not even the
    /// same formula: the reference evaluates `x * (1 + x^16)^(-1/16)`
    /// head-on, while the cheap one splits at `|x| = 1` and works with the
    /// reciprocal beyond it to keep the powers small. Each is sound on its
    /// own terms. That they agree is a separate claim, and this is it.
    ///
    /// Only the fast build has both curves to compare; the precise build
    /// does not compile the cheap one at all.
    #[cfg(feature = "fast-math")]
    #[test]
    fn the_fast_knee_matches_the_reference_knee_across_the_clamp() {
        let mut worst_value = 0.0_f32;
        let mut worst_with_slope = 0.0_f32;
        for step in -64_000..=64_000_i32 {
            let normalized = step as f32 / 1_000.0;
            let squared = normalized * normalized;
            let fourth = squared * squared;
            let eighth = fourth * fourth;
            let sixteenth = eighth * eighth;
            let reference = normalized * reciprocal_power_of_two_root(1.0 + sixteenth, 4);
            worst_value =
                worst_value.max((soft_knee_sixteenth_value(normalized) - reference).abs());
            worst_with_slope =
                worst_with_slope.max((soft_knee_sixteenth(normalized).0 - reference).abs());
        }
        assert!(worst_value <= 1.0e-6, "valor: {worst_value}");
        assert!(
            worst_with_slope <= 1.0e-6,
            "con pendiente: {worst_with_slope}"
        );

        let mut worst = 0.0_f32;
        for step in -15_000..=15_000_i32 {
            let normalized = step as f32 / 1_000.0;
            let squared = normalized * normalized;
            let fourth = squared * squared;
            let eighth = fourth * fourth;
            let sixteenth = eighth * eighth;
            let thirty_second = sixteenth * sixteenth;
            let reference = normalized * reciprocal_power_of_two_root(1.0 + thirty_second, 5);
            worst = worst.max((soft_knee_thirty_second_value(normalized) - reference).abs());
        }
        assert!(worst <= 1.0e-6, "orden 32: {worst}");
    }

    /// The slope the solver steps with is the slope of the curve it solves.
    ///
    /// `cell_output_with_slope` hands back a derivative alongside its value,
    /// and `solve_feedback` multiplies those derivatives into the Newton
    /// step. Nothing checked the two against each other. It matters more
    /// here than it would elsewhere: a Newton solve run to convergence
    /// lands on the same root whatever Jacobian it used, but this one stops
    /// after a single iteration through most of the range, and a one-step
    /// correction is only as good as the slope it was scaled by.
    ///
    /// The bounds are deliberately loose, and they differ by build. Away
    /// from the clamp corners the cheap curve's slope disagrees by at most
    /// four percent and the precise curve's by ten -- the reference branch
    /// carries the worse Jacobian of the two, which is the second place
    /// this file's "precise" build turns out not to be the more accurate
    /// one. Pinning each at a little above what it measures says what is
    /// true today without going red on a last-bit change. Points where the
    /// central difference straddles a corner are skipped: the curve has no
    /// derivative there and the comparison means nothing.
    #[test]
    fn the_slope_the_solver_steps_with_is_the_slope_of_the_curve() {
        #[cfg(feature = "fast-math")]
        let limit = 6.0e-2_f32;
        #[cfg(not(feature = "fast-math"))]
        let limit = 1.2e-1_f32;

        for profile in FILTER_PROFILES {
            let ceiling = output_ceiling(profile);
            let mut worst = 0.0_f32;
            let mut worst_at = 0.0_f32;
            for step in -40_000..=40_000_i32 {
                let value = step as f32 / 10_000.0 * ceiling * 4.0;
                let window = (value.abs() * 1.0e-3).max(1.0e-4);
                let (centre, slope) = cell_output_with_slope(value, profile);
                let left = cell_output_with_slope(value - window, profile).0;
                let right = cell_output_with_slope(value + window, profile).0;
                let rising = (centre - left) / window;
                let falling = (right - centre) / window;
                if (rising - falling).abs() > 0.05 * rising.abs().max(falling.abs()).max(1.0e-3) {
                    continue;
                }
                let numeric = (right - left) / (2.0 * window);
                let error = (slope - numeric).abs() / numeric.abs().max(1.0e-3);
                if error > worst {
                    worst = error;
                    worst_at = value;
                }
            }
            assert!(worst <= limit, "peor desacuerdo {worst} en {worst_at}");
        }
    }

    #[test]
    fn coefficient_caches_are_sample_exact_when_rebuilt() {
        let mut cached = Cem3320Filter::with_profile(3);
        for sample in 0..256 {
            let input = libm::sinf(sample as f32 * 0.047) * 3.0;
            let _ = cached.next_with_character(input, 2_300.0, 0.74, 192_000.0, 0.4);
        }
        let mut rebuilt = cached;
        for sample in 0..2_048 {
            rebuilt.coefficient_cache = FilterCoefficientCache::default();
            let input = libm::sinf(sample as f32 * 0.061) * 4.0;
            let cutoff = if sample < 1_024 { 2_300.0 } else { 4_700.0 };
            let cached_output = cached.next_with_character(input, cutoff, 0.74, 192_000.0, 0.4);
            let rebuilt_output = rebuilt.next_with_character(input, cutoff, 0.74, 192_000.0, 0.4);
            assert_eq!(cached_output.to_bits(), rebuilt_output.to_bits());
            assert_eq!(cached.last_output.to_bits(), rebuilt.last_output.to_bits());
        }
    }

    #[test]
    fn four_pole_candidate_is_finite_across_supported_rates() {
        for sample_rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for profile in 0..FILTER_PROFILES.len() {
                let mut filter = Cem3320Filter::with_profile(profile);
                for index in 0..32_768 {
                    let input = libm::sinf(index as f32 * 0.173) * 4.0;
                    let cutoff = 10.0 + (index % 20_000) as f32;
                    let resonance = (index % 128) as f32 / 127.0;
                    assert!(
                        filter
                            .next(input, cutoff, resonance, sample_rate)
                            .is_finite()
                    );
                }
            }
        }
    }

    #[test]
    fn five_chip_population_stays_inside_published_limits() {
        for profile in FILTER_PROFILES {
            assert!((57.5..=62.5).contains(&profile.pole_sensitivity_mv_per_decade));
            assert!((0.8..=1.2).contains(&profile.resonance_gm_ratio));
            assert!(
                (RESONANCE_INPUT_MINIMUM_OHMS..=RESONANCE_INPUT_MAXIMUM_OHMS)
                    .contains(&profile.resonance_input_ohms)
            );
            assert!(
                (OUTPUT_BUFFER_SWING_MINIMUM_VOLTS..=OUTPUT_BUFFER_SWING_TYPICAL_VOLTS)
                    .contains(&profile.output_buffer_swing_volts)
            );
            assert!(
                (OUTPUT_BUFFER_SLEW_MINIMUM_VOLTS_PER_SECOND
                    ..=OUTPUT_BUFFER_SLEW_TYPICAL_VOLTS_PER_SECOND)
                    .contains(&profile.output_buffer_slew_volts_per_second)
            );
            assert!((10.0..=14.0).contains(&profile.output_clip_vpp));
            assert!((0.001..=0.003).contains(&profile.passband_second_harmonic));
        }
    }

    #[test]
    fn populated_pole_network_is_four_matched_150_pf_unity_cells() {
        assert_eq!(STAGE_COUNT, 4);
        assert_eq!(POLE_CAPACITANCE_FARADS, 150.0e-12);
        assert!((equivalent_feedback_ohms() - 90_909.09).abs() < 0.01);
        assert!((0.999..=1.0).contains(&interstage_passband_gain()));
    }

    #[test]
    fn predicted_signal_path_contains_exactly_four_nonlinear_cells() {
        let filter = Cem3320Filter::default();
        let profile = FILTER_PROFILES[filter.profile_index];
        let input = output_ceiling(profile) * 0.9;
        let (predicted, _) = filter.predict_path(input, 1.0, profile);

        let mut four_cells = input;
        for (index, &point) in filter.operating_points.iter().enumerate() {
            if index > 0 {
                four_cells *= interstage_passband_gain();
            }
            four_cells = cell_output_at(four_cells, profile, point);
        }
        let five_cells = cell_output_at(
            four_cells * interstage_passband_gain(),
            profile,
            filter.operating_points[STAGE_COUNT - 1],
        );

        assert!((predicted - four_cells).abs() < 1.0e-6);
        assert!((predicted - five_cells).abs() > 1.0e-4);
    }

    #[test]
    fn populated_resonance_control_reaches_fifty_microamps() {
        assert_eq!(resonance_control_current_amps(0.0), 0.0);
        // Code 120 is the 10.000 V panel ceiling through R4414's 200 kohm.
        assert!((resonance_control_current_amps(120.0 / 127.0) - 50.0e-6).abs() < 1.0e-9);
    }

    #[test]
    fn cell_operating_points_follow_the_sd431_bias_network() {
        // Typical I_REF (63 uA) on the published network: IN A rests high,
        // then the 91k/240k cells alternate about the 6.9 V window centre.
        let typical = FilterProfile {
            reference_current_amps: 63.0e-6,
            ..FILTER_PROFILES[2]
        };
        let offsets = cell_operating_points(typical).map(|point| point.offset_volts);
        assert!((0.6..0.8).contains(&offsets[0]), "{offsets:?}");
        assert!((-1.2..-0.9).contains(&offsets[1]), "{offsets:?}");
        assert!((0.7..1.0).contains(&offsets[2]), "{offsets:?}");
        assert!((-1.4..-1.1).contains(&offsets[3]), "{offsets:?}");
        for profile in FILTER_PROFILES {
            assert!((45.0e-6..=85.0e-6).contains(&profile.reference_current_amps));
            for point in cell_operating_points(profile) {
                // Every rest point stays inside its own swing window.
                assert!(point.offset_volts.abs() < output_ceiling(profile) * 0.5);
            }
        }
    }

    #[test]
    fn offset_cells_are_silent_at_rest_and_clip_asymmetrically() {
        let profile = FILTER_PROFILES[2];
        let point = cell_operating_points(profile)[3];
        let mut stage = TptStage::default();
        assert_eq!(stage.next(0.0, 0.5, profile, point), 0.0);
        let ceiling = output_ceiling(profile);
        let up = cell_output(100.0 + point.offset_volts, profile) - point.rest_output_volts;
        let down = cell_output(-100.0 + point.offset_volts, profile) - point.rest_output_volts;
        assert!((up + down).abs() > 0.5 * point.offset_volts.abs());
        assert!(up <= ceiling - point.offset_volts + 0.1);
    }

    #[test]
    fn modified_linear_resonance_cell_matches_published_anchor_and_flattens() {
        let gm_at_reference = resonance_gm_from_current(RESONANCE_GM_REFERENCE_AMPS);
        assert!((gm_at_reference - RESONANCE_GM_AT_REFERENCE_MHOS).abs() < 1.0e-8);
        assert!((RESONANCE_GM_HALF_SATURATION_AMPS - 120.0e-6).abs() < 1.0e-10);
        assert!(
            (resonance_gm_from_current(RESONANCE_GM_HALF_SATURATION_AMPS)
                - RESONANCE_GM_LIMIT_MHOS * 0.5)
                .abs()
                < 1.0e-8
        );

        let first_25_ua = nominal_resonance_gm(0.5) - nominal_resonance_gm(0.0);
        let second_25_ua = nominal_resonance_gm(1.0) - nominal_resonance_gm(0.5);
        assert!(second_25_ua < first_25_ua);
        assert!(nominal_resonance_gm(1.0) < RESONANCE_GM_LIMIT_MHOS);
    }

    #[test]
    fn rational_resonance_law_tracks_digitized_figure_six_landmarks() {
        // The thick scanned trace was normalized to the tabulated 1 mmho at
        // 100 uA anchor. A six-percent band is wider than the pixel/read error
        // at all three landmarks and avoids treating the graph as a table.
        for (current_amps, digitized_mhos) in [
            (50.0e-6, 625.0e-6),
            (150.0e-6, 1.210e-3),
            (300.0e-6, 1.540e-3),
        ] {
            let modeled = resonance_gm_from_current(current_amps);
            assert!(
                ((modeled - digitized_mhos) / digitized_mhos).abs() <= 0.06,
                "current={current_amps}, modeled={modeled}, digitized={digitized_mhos}"
            );
        }
    }

    #[test]
    fn populated_resonance_return_matches_sd431_and_the_data_sheet_input() {
        let typical = FILTER_PROFILES[0];
        assert!((output_coupling_corner_hz() - 1.063_87).abs() < 1.0e-5);
        assert!((output_buffer_gain() - 3.4).abs() < 1.0e-6);
        assert!((resonance_input_dc_gain(typical) - 0.065_934_07).abs() < 1.0e-7);
        assert!((resonance_input_high_frequency_gain(typical) - 0.031_088_084).abs() < 1.0e-7);
        assert!((resonance_input_pole_hz(typical) - 2.501_399).abs() < 1.0e-5);
    }

    #[test]
    fn u474_load_and_output_stay_inside_the_tl082_characterized_region() {
        for profile in FILTER_PROFILES {
            assert!(output_buffer_audio_load_ohms(profile) >= 10_000.0);
            assert!(output_buffer(100.0, profile) <= profile.output_buffer_swing_volts);
            assert!(output_buffer(-100.0, profile) >= -profile.output_buffer_swing_volts);
            let ten_volt_output = output_buffer(10.0, profile);
            assert!((ten_volt_output / 10.0 - 1.0).abs() < 0.0001);
        }
    }

    #[test]
    fn u474_late_knee_preserves_the_published_ten_volt_linearity() {
        const SAMPLE_COUNT: usize = 4_096;
        const CYCLES: usize = 17;
        for profile in FILTER_PROFILES {
            let mut fundamental_sine = 0.0;
            let mut fundamental_cosine = 0.0;
            let mut third_sine = 0.0;
            let mut third_cosine = 0.0;
            for index in 0..SAMPLE_COUNT {
                let phase = 2.0 * core::f32::consts::PI * CYCLES as f32 * index as f32
                    / SAMPLE_COUNT as f32;
                let output = output_buffer(libm::sinf(phase) * 10.0, profile);
                fundamental_sine += output * libm::sinf(phase);
                fundamental_cosine += output * libm::cosf(phase);
                third_sine += output * libm::sinf(phase * 3.0);
                third_cosine += output * libm::cosf(phase * 3.0);
            }
            let fundamental = libm::sqrtf(
                fundamental_sine * fundamental_sine + fundamental_cosine * fundamental_cosine,
            );
            let third = libm::sqrtf(third_sine * third_sine + third_cosine * third_cosine);
            assert!(third / fundamental < 0.0002);
        }
    }

    #[test]
    fn u474_slew_is_inside_the_published_population_and_stateful() {
        for profile in FILTER_PROFILES {
            let sample_rate = 192_000.0 * 4.0;
            let maximum_step = profile.output_buffer_slew_volts_per_second / sample_rate;
            let mut buffer = OutputBuffer::default();
            let positive = buffer.next(100.0, sample_rate, profile);
            assert!(positive > 0.0 && positive <= maximum_step);
            let negative = buffer.next(-100.0, sample_rate, profile);
            assert!(negative < positive);
            assert!((negative - positive).abs() <= maximum_step + 1.0e-6);
        }
    }

    #[test]
    fn u474_prediction_matches_the_committed_slew_step() {
        for sample_rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for profile in FILTER_PROFILES {
                let internal_rate = sample_rate * 4.0;
                let mut buffer = OutputBuffer::default();
                for input in [10.0, -20.0, 4.0, 100.0, -100.0] {
                    let predicted = buffer.predict(input, internal_rate, profile).0;
                    let committed = buffer.next(input, internal_rate, profile);
                    assert_eq!(predicted, committed);
                }
            }
        }
    }

    #[test]
    fn resonance_return_blocks_dc_but_passes_audio() {
        let profile = FILTER_PROFILES[0];
        let mut return_path = ResonanceReturn::default();
        let coefficients = ResonanceReturnCoefficients {
            coupling: one_pole_coefficient(output_coupling_corner_hz(), 48_000.0),
            shunt: one_pole_coefficient(resonance_input_pole_hz(profile), 48_000.0),
        };
        let (initial_audio, initial_pin) = return_path.next(1.0, 48_000.0, profile, coefficients);
        let mut settled_audio = initial_audio;
        let mut settled_pin = initial_pin;
        for _ in 0..240_000 {
            (settled_audio, settled_pin) = return_path.next(1.0, 48_000.0, profile, coefficients);
        }
        assert!((3.39..3.4).contains(&initial_audio));
        assert!(initial_pin > 0.09);
        assert!(settled_audio.abs() < initial_audio * 0.002);
        assert!(
            settled_pin.abs() < initial_pin * 0.002,
            "DC residue: {settled_pin}"
        );
    }

    #[test]
    fn physical_resonance_loop_crosses_four_inside_the_service_window() {
        for (index, profile) in FILTER_PROFILES.into_iter().enumerate() {
            let below = resonance_audio_band_feedback(0.65, profile);
            let inside = resonance_audio_band_feedback(0.95, profile);
            assert!(
                below < FOUR_POLE_OSCILLATION_FEEDBACK,
                "profile {index} crossed early: {below}"
            );
            assert!(
                inside > FOUR_POLE_OSCILLATION_FEEDBACK,
                "profile {index} missed service window: {inside}"
            );
        }
    }

    #[test]
    fn service_scale_trim_compensates_the_return_phase_at_440_and_880_hz() {
        for profile in FILTER_PROFILES {
            let low_pole_hz = service_trimmed_cutoff_hz(440.0, profile);
            let high_pole_hz = service_trimmed_cutoff_hz(880.0, profile);
            assert!((440.0..445.0).contains(&low_pole_hz));
            assert!((880.0..885.0).contains(&high_pole_hz));
            let trim =
                profile.pole_sensitivity_mv_per_decade / NOMINAL_POLE_SENSITIVITY_MV_PER_DECADE;
            assert!((0.95..=1.05).contains(&trim));
        }
    }

    #[test]
    fn five_minute_warmup_motion_is_distinct_and_inside_published_limits() {
        let mut typical = [0.0; 5];
        let mut maximum = [0.0; 5];
        for profile in 0..5 {
            let mut filter = Cem3320Filter::with_profile(profile);
            for _ in 0..(300 * FILTER_WARMUP_UPDATE_RATE_HZ as usize) {
                filter.step_warmup();
            }
            typical[profile] = filter.warmup_frequency_ratio(0.0);
            maximum[profile] = filter.warmup_frequency_ratio(1.0);
            assert!((typical[profile] - 1.0).abs() <= TYPICAL_FILTER_WARMUP_DRIFT_RATIO);
            assert!((maximum[profile] - 1.0).abs() <= MAXIMUM_FILTER_WARMUP_DRIFT_RATIO);
            assert!((maximum[profile] - 1.0).abs() > (typical[profile] - 1.0).abs());
        }
        for index in 0..5 {
            assert!(
                typical[..index]
                    .iter()
                    .all(|previous| (previous - typical[index]).abs() > 1.0e-6)
            );
        }
    }

    #[test]
    fn warmup_elapsed_time_is_independent_of_audio_rate() {
        let mut low_rate = Cem3320Filter::with_profile(3);
        let mut high_rate = Cem3320Filter::with_profile(3);
        for _ in 0..441_000 {
            low_rate.advance_warmup(44_100.0);
        }
        for _ in 0..960_000 {
            high_rate.advance_warmup(96_000.0);
        }
        assert_eq!(low_rate.warmup_position, high_rate.warmup_position);
    }

    #[test]
    fn clipping_span_and_even_harmonic_are_profiled() {
        for profile in FILTER_PROFILES {
            let ceiling = profile.output_clip_vpp * 0.5;
            assert!(cell_output(100.0, profile) <= ceiling);
            assert!(cell_output(-100.0, profile) >= -ceiling);
            let positive = cell_output(1.0, profile);
            let negative = cell_output(-1.0, profile);
            assert!(positive + negative > 0.0, "missing even-order asymmetry");
            assert!(
                positive + negative < 0.02,
                "asymmetry exceeds candidate bound"
            );
        }
    }

    #[test]
    fn four_cell_passband_distortion_matches_the_published_filter_bound() {
        fn harmonic(profile: FilterProfile, harmonic: usize) -> f32 {
            const SAMPLE_COUNT: usize = 4_096;
            const CYCLES: usize = 17;
            let ceiling = profile.output_clip_vpp * 0.5;
            let amplitude = ceiling * SPECIFIED_SIGNAL_FRACTION_OF_CLIP;
            let mut sine = 0.0_f32;
            let mut cosine = 0.0_f32;
            for index in 0..SAMPLE_COUNT {
                let phase = 2.0 * core::f32::consts::PI * CYCLES as f32 * index as f32
                    / SAMPLE_COUNT as f32;
                let mut output = libm::sinf(phase) * amplitude;
                for index in 0..STAGE_COUNT {
                    if index > 0 {
                        output *= interstage_passband_gain();
                    }
                    output = cell_output(output, profile);
                }
                sine += output * libm::sinf(phase * harmonic as f32);
                cosine += output * libm::cosf(phase * harmonic as f32);
            }
            2.0 * libm::sqrtf(sine * sine + cosine * cosine) / SAMPLE_COUNT as f32
        }

        for profile in FILTER_PROFILES {
            let fundamental = harmonic(profile, 1);
            let second = harmonic(profile, 2) / fundamental;
            let third = harmonic(profile, 3) / fundamental;
            assert!(
                (profile.passband_second_harmonic * 0.8..=profile.passband_second_harmonic * 1.2)
                    .contains(&second),
                "H2 ratio {second} missed profile target"
            );
            assert!(
                second > third,
                "third harmonic dominated: H2={second}, H3={third}"
            );
        }
    }

    /// The solve, over states the filter can actually be in.
    ///
    /// This used to be four cutoffs by four resonances by five inputs --
    /// eighty points, one rate, one state, and `solve_feedback` called
    /// directly with a state left over from an unrelated configuration.
    /// That last part matters more than the count. A dense grid over
    /// PARAMETERS is not a dense grid over reachable STATES: asked for
    /// coefficients the state could never have produced, the solver leaves
    /// residuals at operating points the instrument cannot reach, and one
    /// spends the afternoon chasing them. This steps the filter instead,
    /// and measures the residual of the solve it really performs, sample
    /// after sample, with whatever state the previous sample left.
    ///
    /// Over twelve million such solves it separates into three regions.
    ///
    /// The single-iteration path -- the `delayed-low-resonance` shortcut,
    /// below both the self-oscillation window and a coefficient of 0.35 --
    /// leaves up to 4.4e-2. That is the shortcut working as designed: one
    /// Newton step from the previous output, not a solve.
    ///
    /// The three-iteration path closes the loop to under a microvolt while
    /// the coefficient stays under about 0.6.
    ///
    /// Above that Newton stops closing it on its own, and
    /// `solve_feedback_bracketed` takes over. The region begins around a
    /// coefficient of 0.61 with resonance from 0.3 -- 30 kHz at the
    /// shipping filter's 96, which the panel alone does not reach but
    /// keyboard tracking and the filter envelope do -- and it is worst once
    /// the cutoff clamp pins the coefficient at 0.863.
    ///
    /// The mechanism is not the one it looks like, which is why it is
    /// written down. The estimate never leaves the rails, and the loop is
    /// continuous between them: swept at eighty thousand points it has one
    /// sign change and no jump larger than 6e-4. What happens is that the
    /// first step starts from a saturated cell, where the path slope is
    /// 1e-13 and the derivative is therefore 1, so the correction is the
    /// whole residual and the estimate lands on the far side of the root.
    /// Sometimes the steps after it shrink and it converges by the fourth;
    /// for about a quarter of the samples they do not, and the estimate
    /// settles into a cycle no iteration count escapes -- sixty-four leave
    /// the residual three did, and the worst stayed at 7.9 V.
    ///
    /// With the bracketed fallback the same region closes to under a tenth
    /// of a millivolt.
    #[test]
    fn nonlinear_feedback_solver_closes_the_instantaneous_loop() {
        /// Where the three-iteration solve stops closing the loop.
        const CONVERGENT_COEFFICIENT: f32 = 0.6;
        let mut worst_one_step = 0.0_f32;
        let mut worst_convergent = 0.0_f32;
        let mut worst_beyond = 0.0_f32;
        let mut solves = 0_u32;

        for (profile_index, profile) in FILTER_PROFILES.into_iter().enumerate() {
            for &sample_rate in &[96_000.0_f32, 192_000.0] {
                for cutoff_step in 0..12 {
                    let cutoff_log2_hz = 4.0 + cutoff_step as f32 * 1.4;
                    for resonance_step in 0..=10 {
                        let resonance = resonance_step as f32 / 10.0;
                        for &drive in &[0.5_f32, 12.0] {
                            let mut filter = Cem3320Filter::with_profile(profile_index);
                            for index in 0..900 {
                                let input = libm::sinf(index as f32 * 0.0713) * drive;
                                let coefficient = filter.coefficient_cache.stage_coefficient(
                                    cutoff_log2_hz,
                                    sample_rate,
                                    0.5,
                                    filter.warmup_position,
                                    filter.profile_index,
                                    profile,
                                );
                                let resonance_drive = filter.coefficient_cache.resonance_drive(
                                    resonance,
                                    filter.profile_index,
                                    profile,
                                );
                                let coefficients = filter.coefficient_cache.resonance_return(
                                    sample_rate,
                                    filter.profile_index,
                                    profile,
                                );
                                if index > 300 && resonance_drive > 0.0 {
                                    let solved = filter.solve_feedback(
                                        input,
                                        coefficient,
                                        resonance_drive,
                                        sample_rate,
                                        profile,
                                        coefficients,
                                    );
                                    let (voltage, _) = filter.resonance_return.predict(
                                        solved,
                                        sample_rate,
                                        profile,
                                        coefficients,
                                    );
                                    let (predicted, _) = filter.predict_path(
                                        input - voltage * resonance_drive,
                                        coefficient,
                                        profile,
                                    );
                                    let residual = (solved - predicted).abs();
                                    solves += 1;
                                    // Wherever the loop lands it stays
                                    // inside the rails, which is why a
                                    // solve that does not close is a colour
                                    // and not a failure.
                                    assert!(
                                        solved.is_finite()
                                            && solved.abs() <= output_ceiling(profile) * 1.001,
                                        "fuera de los rieles: {solved}"
                                    );
                                    if resonance_drive < resonance_drive_gain(0.65, profile)
                                        && coefficient < 0.35
                                    {
                                        worst_one_step = worst_one_step.max(residual);
                                    } else if coefficient < CONVERGENT_COEFFICIENT {
                                        worst_convergent = worst_convergent.max(residual);
                                    } else {
                                        worst_beyond = worst_beyond.max(residual);
                                    }
                                }
                                let _ = filter.next_with_character_log2(
                                    input,
                                    cutoff_log2_hz,
                                    resonance,
                                    sample_rate,
                                    0.5,
                                );
                            }
                        }
                    }
                }
            }
        }

        assert!(
            solves > 1_000_000,
            "el barrido apenas ejercito el solver: {solves}"
        );
        assert!(
            worst_one_step <= 5.0e-2,
            "el atajo de una iteracion: {worst_one_step}"
        );
        assert!(
            worst_convergent <= 1.0e-5,
            "por debajo del coeficiente {CONVERGENT_COEFFICIENT}: {worst_convergent}"
        );
        assert!(
            worst_beyond <= 1.0e-4,
            "el rincon del clamp quedo sin cerrar: {worst_beyond}"
        );
    }

    #[test]
    fn legacy_feedback_solver_spot_checks() {
        let mut filter = Cem3320Filter::default();
        for index in 0..4_096 {
            let input = libm::sinf(index as f32 * 0.071) * 4.0;
            let _ = filter.next(input, 1_700.0, 0.92, 192_000.0);
        }
        let profile = FILTER_PROFILES[filter.profile_index];
        let resonance_coefficients = ResonanceReturnCoefficients {
            coupling: one_pole_coefficient(output_coupling_corner_hz(), 192_000.0),
            shunt: one_pole_coefficient(resonance_input_pole_hz(profile), 192_000.0),
        };
        for cutoff_hz in [50.0, 1_000.0, 12_000.0, 60_000.0] {
            let g = libm::tanf(core::f32::consts::PI * cutoff_hz / 192_000.0);
            let coefficient = g / (1.0 + g);
            for resonance in [0.1, 0.5, 0.8, 1.0] {
                let resonance_drive = resonance_drive_gain(resonance, profile);
                for input in [-16.0, -4.0, 0.0, 4.0, 16.0] {
                    let solved = filter.solve_feedback(
                        input,
                        coefficient,
                        resonance_drive,
                        192_000.0,
                        profile,
                        resonance_coefficients,
                    );
                    let (resonance_voltage, _) = filter.resonance_return.predict(
                        solved,
                        192_000.0,
                        profile,
                        resonance_coefficients,
                    );
                    let (predicted, _) = filter.predict_path(
                        input - resonance_voltage * resonance_drive,
                        coefficient,
                        profile,
                    );
                    assert!(
                        (solved - predicted).abs() < 4.0e-4,
                        "cutoff={cutoff_hz}, resonance={resonance}, input={input}, residual={}",
                        solved - predicted
                    );
                }
            }
        }
    }

    #[test]
    fn low_cutoff_rejects_more_high_frequency_energy() {
        fn render(cutoff: f32) -> f32 {
            let mut filter = Cem3320Filter::default();
            let mut energy = 0.0;
            for index in 0..16_384 {
                let input =
                    libm::sinf(2.0 * core::f32::consts::PI * 6_000.0 * index as f32 / 48_000.0);
                let output = filter.next(input, cutoff, 0.0, 48_000.0);
                if index > 4_096 {
                    energy += output * output;
                }
            }
            energy
        }
        assert!(render(8_000.0) > render(500.0) * 100.0);
    }

    #[test]
    fn resonance_extends_the_impulse_decay() {
        fn tail_energy(resonance: f32) -> f32 {
            let mut filter = Cem3320Filter::default();
            let mut energy = 0.0;
            for index in 0..24_000 {
                let input = if index == 0 { 0.1 } else { 0.0 };
                let output = filter.next(input, 1_000.0, resonance, 48_000.0);
                if index > 1_000 {
                    energy += output * output;
                }
            }
            energy
        }
        assert!(tail_energy(0.9) > tail_energy(0.0) * 100.0);
    }

    #[test]
    fn zero_input_and_zero_resonance_decay_to_rest() {
        let mut filter = Cem3320Filter::default();
        let _ = filter.next(1.0, 4_000.0, 0.0, 48_000.0);
        for _ in 0..32_768 {
            let _ = filter.next(0.0, 4_000.0, 0.0, 48_000.0);
        }
        assert!(filter.energy() < 2.0e-6);
    }

    #[test]
    fn self_oscillation_begins_inside_the_service_manual_window() {
        fn late_peak(profile: usize, resonance: f32) -> f32 {
            let mut filter = Cem3320Filter::with_profile(profile);
            let mut peak = 0.0_f32;
            for index in 0..192_000 {
                let output = filter.next(0.0, 1_000.0, resonance, 48_000.0);
                if index > 144_000 {
                    peak = peak.max(output.abs());
                }
            }
            peak
        }

        for profile in 0..FILTER_PROFILES.len() {
            let below_window = late_peak(profile, 0.65);
            let inside_window = late_peak(profile, 0.95);
            assert!(
                below_window < 0.001,
                "profile {profile} oscillated too early: {below_window}"
            );
            assert!(
                inside_window > 0.01,
                "profile {profile} did not sustain: {inside_window}"
            );
        }
    }

    #[test]
    fn self_oscillation_frequency_tracks_cutoff_across_supported_rates() {
        const CUTOFF_HZ: f32 = 1_000.0;
        let mut measurements = [0.0; 4];
        for (index, sample_rate) in [44_100.0, 48_000.0, 96_000.0, 192_000.0]
            .into_iter()
            .enumerate()
        {
            let mut filter = Cem3320Filter::default();
            let settle_samples = sample_rate as usize;
            for _ in 0..settle_samples {
                let _ = filter.next(0.0, CUTOFF_HZ, 120.0 / 127.0, sample_rate);
            }

            let mut previous = filter.next(0.0, CUTOFF_HZ, 120.0 / 127.0, sample_rate);
            let mut rising_crossings = 0;
            for _ in 0..settle_samples {
                let output = filter.next(0.0, CUTOFF_HZ, 120.0 / 127.0, sample_rate);
                rising_crossings += usize::from(previous <= 0.0 && output > 0.0);
                previous = output;
            }
            measurements[index] = rising_crossings as f32;
        }
        for (sample_rate, measured_hz) in [44_100.0, 48_000.0, 96_000.0, 192_000.0]
            .into_iter()
            .zip(measurements)
        {
            assert!(
                (measured_hz - CUTOFF_HZ).abs() <= CUTOFF_HZ * 0.001,
                "rate={sample_rate}, measured={measured_hz}, all={measurements:?}"
            );
        }
    }

    #[test]
    fn self_oscillation_honors_the_service_calibration_pair() {
        for sample_rate in [48_000.0, 192_000.0] {
            for expected_hz in [440.0, 880.0] {
                let mut filter = Cem3320Filter::default();
                for _ in 0..sample_rate as usize {
                    let _ = filter.next(0.0, expected_hz, 1.0, sample_rate);
                }

                let mut previous = filter.next(0.0, expected_hz, 1.0, sample_rate);
                let mut rising_crossings = 0;
                for _ in 0..(sample_rate as usize * 2) {
                    let output = filter.next(0.0, expected_hz, 1.0, sample_rate);
                    rising_crossings += usize::from(previous <= 0.0 && output > 0.0);
                    previous = output;
                }
                let measured_hz = rising_crossings as f32 * 0.5;
                assert!(
                    (measured_hz - expected_hz).abs() <= 1.0,
                    "rate={sample_rate}, expected={expected_hz}, measured={measured_hz}"
                );
            }
        }
    }
}
