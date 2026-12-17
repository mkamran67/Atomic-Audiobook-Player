import { useEffect, useCallback } from 'react';
import { useAppDispatch, useAppSelector } from '../store';
import { setBooks, setLibraryLoaded, addBook } from '../store/librarySlice';
import { scanStarted, scanProgress, scanComplete, scanError, scanCancelled } from '../store/scannerSlice';
import { useRootDirectories } from './useRootDirectories';
import { api } from '../api';

export function useScanLibrary() {
  const dispatch = useAppDispatch();
  const { isScanning, progress, currentDir, error } = useAppSelector((s) => s.scanner);
  const { directories } = useRootDirectories();

  // Load cached library on mount
  useEffect(() => {
    api.loadLibrary().then((books) => {
      if (books && books.length > 0) {
        dispatch(setBooks(books));
      } else {
        dispatch(setLibraryLoaded());
      }
    });
  }, [dispatch]);

  // Subscribe to scanner IPC events
  useEffect(() => {
    const unsubs = [
      api.onScanProgress((data) => dispatch(scanProgress(data))),
      api.onBookFound((book) => dispatch(addBook(book))),
      api.onScanComplete(() => dispatch(scanComplete())),
      api.onScanError((data) => dispatch(scanError(data.message))),
    ];
    return () => unsubs.forEach((fn) => fn());
  }, [dispatch]);

  const startScan = useCallback((dirs?: string[]) => {
    const scanDirs = dirs ?? directories;
    if (scanDirs.length === 0) return;
    dispatch(scanStarted());
    api.startScan(scanDirs);
  }, [dispatch, directories]);

  const scanDirectories = useCallback((dirs: string[]) => {
    if (dirs.length === 0) return;
    dispatch(scanStarted());
    api.startScan(dirs);
  }, [dispatch]);

  const cancel = useCallback(() => {
    api.cancelScan();
    dispatch(scanCancelled());
  }, [dispatch]);

  return { isScanning, progress, currentDir, error, startScan, scanDirectories, cancelScan: cancel };
}
