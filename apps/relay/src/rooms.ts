// Who is connected to whom. One room is one copy of Sheetlog plus the Office panels paired with it.
// Kept in memory only: when everyone leaves, the room is gone.

export interface Peer {
  sendText(message: object): void;
  sendBinary(data: Buffer): void;
  close(code: number): void;
}

interface Room {
  desktop: Peer | null;
  panels: Map<number, Peer>;
}

export const MAX_PANELS = 16;
export const CLOSE = { badRequest: 4000, joinTimeout: 4001, tooBusy: 4002, replaced: 4003, roomFull: 4004, goingAway: 1001 } as const;

export class Rooms {
  private readonly rooms = new Map<string, Room>();
  private nextPanel = 1;

  get size(): number {
    return this.rooms.size;
  }

  private room(id: string): Room {
    let r = this.rooms.get(id);
    if (!r) this.rooms.set(id, (r = { desktop: null, panels: new Map() }));
    return r;
  }

  /** Returns what to do with this peer's messages and how to remove it, or null if the room is full. */
  join(id: string, role: 'desktop' | 'panel', peer: Peer): { receive(data: Buffer): void; leave(): void } | null {
    const room = this.room(id);
    const tidy = () => { if (!room.desktop && !room.panels.size && this.rooms.get(id) === room) this.rooms.delete(id); };

    if (role === 'desktop') {
      // Usually the same computer reconnecting before the old connection timed out.
      room.desktop?.close(CLOSE.replaced);
      room.desktop = peer;
      for (const p of room.panels.values()) p.sendText({ t: 'desktop', online: true });
      return {
        receive(data) {
          if (data.length < 5) return;
          room.panels.get(data.readUInt32BE(0))?.sendBinary(data.subarray(4));
        },
        leave() {
          if (room.desktop !== peer) return;
          room.desktop = null;
          for (const p of room.panels.values()) p.sendText({ t: 'desktop', online: false });
          tidy();
        },
      };
    }

    if (room.panels.size >= MAX_PANELS) return null;
    const number = this.nextPanel;
    this.nextPanel = (this.nextPanel % 0xffff_fffe) + 1;
    const prefix = Buffer.alloc(4);
    prefix.writeUInt32BE(number);
    room.panels.set(number, peer);
    peer.sendText({ t: 'desktop', online: room.desktop !== null });
    return {
      receive(data) { room.desktop?.sendBinary(Buffer.concat([prefix, data])); },
      leave() {
        room.panels.delete(number);
        room.desktop?.sendText({ t: 'left', panel: number });
        tidy();
      },
    };
  }
}
