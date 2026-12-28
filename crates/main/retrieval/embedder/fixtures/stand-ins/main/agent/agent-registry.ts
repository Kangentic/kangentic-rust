// The change sweep only asks this for an agent's tools when it is not given them, and the recordings give them. The real
// one loads every agent, and some of those read the disk while they load as Linux.
export const agentRegistry = {
  getBySessionType(): never {
    throw new Error('a recording has to pass toolsFor');
  },
};
