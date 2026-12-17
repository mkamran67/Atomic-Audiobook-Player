import { useState, useEffect } from 'react';
import { api } from '../api';

export function useRootDirectories() {
  const [directories, setDirectories] = useState<string[]>([]);
  const [loaded, setLoaded] = useState(false);

  useEffect(() => {
    api.loadDirectories().then((dirs) => {
      setDirectories(dirs);
      setLoaded(true);
    });
  }, []);

  const save = (dirs: string[]) => {
    setDirectories(dirs);
    api.saveDirectories(dirs);
  };

  const addDirectory = (path: string) => {
    if (!directories.includes(path)) {
      save([...directories, path]);
    }
  };

  const removeDirectory = (path: string) => {
    save(directories.filter((d) => d !== path));
  };

  return { directories, addDirectory, removeDirectory, loaded };
}
