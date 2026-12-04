import { useFormFactor } from "../lib/ui";
import { useTvMode } from "../tv/tvMode";

/** Whether this screen gets the desk app (src/desk): any computer or tablet not in TV mode. */
export function useDeskUi() {
  const { form } = useFormFactor();
  const tv = useTvMode();
  return form !== "phone" && !tv;
}
