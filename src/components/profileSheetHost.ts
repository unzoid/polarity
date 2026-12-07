/**
 * The profile menu (desk/Profiles.tsx on desktop/tablet, or ProfileMenu.tsx's sheet on phone) always
 * hosts Friends and "Join a Watch Party" as views inside itself. TV mode has its own panels.
 */
export function useProfileMenuHosts() {
  return true;
}
