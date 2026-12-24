// What a part of another crate draws in a recording: its name, and what it is given.
export const part = (name: string, given: object = {}) => <div data-part={name} data-given={JSON.stringify(given)} />;
