/** The numbers in a line, signed as written: what a count test asserts, so a new wording breaks nothing. */
export const numbersIn = (line: string | undefined): string[] => line?.match(/[+−-]?\d+(?:\.\d+)?/g) ?? [];
