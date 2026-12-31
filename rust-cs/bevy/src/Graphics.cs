namespace RustCS
{
    using System;
    using RustCS.Ecs;

    public readonly struct Image : IAsset
    {
        public static AssetHandle Load(string path) => Host.LoadImage(path);
    }

    /// A regular grid of frames in source pixels, starting at the top left.
    public struct SpriteSheet
    {
        public AssetHandle Image;
        public int FrameWidth;
        public int FrameHeight;
        public int Columns;
        public int Rows;

        public SpriteSheet(AssetHandle image, int frameWidth, int frameHeight, int columns, int rows = 1)
        {
            if (!Host.IsImage(image)) throw new ArgumentException("Unknown image handle.", nameof(image));
            if (frameWidth <= 0) throw new ArgumentOutOfRangeException(nameof(frameWidth));
            if (frameHeight <= 0) throw new ArgumentOutOfRangeException(nameof(frameHeight));
            if (columns <= 0) throw new ArgumentOutOfRangeException(nameof(columns));
            if (rows <= 0 || rows > int.MaxValue / columns) throw new ArgumentOutOfRangeException(nameof(rows));
            Image = image;
            FrameWidth = frameWidth;
            FrameHeight = frameHeight;
            Columns = columns;
            Rows = rows;
        }

        public readonly int FrameCount => checked(Columns * Rows);

        public readonly SpriteRegion Region(int frame)
        {
            if (frame < 0 || frame >= FrameCount) throw new ArgumentOutOfRangeException(nameof(frame));
            return new SpriteRegion {
                X = (frame % Columns) * (float)FrameWidth, Y = (frame / Columns) * (float)FrameHeight,
                Width = FrameWidth, Height = FrameHeight
            };
        }

        public readonly Sprite Sprite(int frame, float width = 0, float height = 0) => new Sprite {
            Image = Image, Region = Region(frame), Width = width, Height = height,
            Tint = new Color { R = 1, G = 1, B = 1, A = 1 }
        };
    }

    /// Playback is explicit so the caller controls schedule, time scaling and pause.
    [Component]
    public struct SpriteAnimation
    {
        public SpriteSheet Sheet;
        public Timer Clock;
        public int FirstFrame;
        public int FrameCount;
        public int Frame;
        public bool Loop;
        public bool Finished;

        public SpriteAnimation(SpriteSheet sheet, int firstFrame, int frameCount, float fps, bool loop = true)
        {
            if (firstFrame < 0 || firstFrame >= sheet.FrameCount)
                throw new ArgumentOutOfRangeException(nameof(firstFrame));
            if (frameCount <= 0 || frameCount > sheet.FrameCount - firstFrame)
                throw new ArgumentOutOfRangeException(nameof(frameCount));
            if (!float.IsFinite(fps) || fps <= 0 || !float.IsFinite(1 / fps))
                throw new ArgumentOutOfRangeException(nameof(fps));
            Sheet = sheet;
            Clock = Timer.Repeating(1 / fps);
            FirstFrame = Frame = firstFrame;
            FrameCount = frameCount;
            Loop = loop;
        }

        public bool Paused { readonly get => Clock.Paused; set => Clock.Paused = value; }

        public readonly Prefab Prefab(float width = 0, float height = 0) =>
            new Prefab(Sheet.Sprite(Frame, width, height), this);

        public void Restart()
        {
            Clock.Reset();
            Frame = FirstFrame;
            Finished = false;
        }

        public void Tick(ref Sprite sprite, float deltaSeconds)
        {
            if (FrameCount == 0) return;
            if (!Finished && Clock.Tick(deltaSeconds))
            {
                long next = (long)Frame - FirstFrame + Clock.Completions;
                if (!Loop && next >= FrameCount)
                {
                    Frame = FirstFrame + FrameCount - 1;
                    Finished = true;
                }
                else Frame = FirstFrame + (int)(next % FrameCount);
            }
            sprite.Image = Sheet.Image;
            sprite.Region = Sheet.Region(Frame);
        }
    }
}
