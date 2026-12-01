# A Tk app (no accessibility tree): text drawn on a canvas, and a button-like area.
import tkinter as tk

root = tk.Tk()
root.title("Pixel Game")
root.geometry("520x320+700+80")
c = tk.Canvas(root, width=520, height=320, bg="white", highlightthickness=0)
c.pack()
c.create_text(260, 60, text="Level 1 Ready", font=("DejaVu Sans", 22), fill="black")
c.create_rectangle(170, 180, 350, 240, fill="#2a6", outline="")
c.create_text(260, 210, text="Continue", font=("DejaVu Sans", 18), fill="white")


def click(e):
    if 170 <= e.x <= 350 and 180 <= e.y <= 240:
        c.delete("all")
        c.create_text(260, 120, text="Level 2 Started", font=("DejaVu Sans", 22), fill="black")


c.bind("<Button-1>", click)
root.mainloop()
