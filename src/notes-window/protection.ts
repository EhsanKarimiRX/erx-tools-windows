import { createContext, useContext } from "react";

export const Protection = createContext({
  hasTpm: false,
  hello: false,
  setHello: (_value: boolean) => {},
});
export const useProtection = () => useContext(Protection);
