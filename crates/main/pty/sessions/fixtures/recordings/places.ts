/** A recording that answers otherwise since 0.74.0 in some of its cases keeps the others, and `newer/` records those. */
interface Recording<Input> { inputs: Input[] }

export const casesAt = <Input, Kind extends Recording<Input>>(recording: Kind & Recording<Input>, places: number[]): Kind => ({ ...recording, inputs: places.map((place) => recording.inputs[place]) });
export const casesBesides = <Input, Kind extends Recording<Input>>(recording: Kind & Recording<Input>, places: number[]): Kind => ({ ...recording, inputs: recording.inputs.filter((_, place) => !places.includes(place)) });
