// When Cancel is off, on every form and page: nothing changed, so there is nothing to take back, or its save is on the way.
export type SaveStage = "rest" | "checking" | "running";

export const cancelOff = (nothingChanged: boolean, stage: SaveStage): boolean => nothingChanged || stage !== "rest";
