import { createContext, useContext } from 'react';

/** Whether the page list is open, on screens too narrow to show it beside the page. */
export const SidebarContext = createContext<{ open: boolean; setOpen: (open: boolean) => void }>({
  open: false,
  setOpen: () => {},
});

export const useSidebar = () => useContext(SidebarContext);
